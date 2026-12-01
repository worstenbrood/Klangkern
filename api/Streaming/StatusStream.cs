using System.Collections.Concurrent;
using System.Net.WebSockets;
using System.Text.Json;
using System.Threading.Channels;
using Klangkern.Api.Engine;
using Klangkern.Api.Endpoints;

namespace Klangkern.Api.Streaming;

/// <summary>Shares a single engine status poll across all connected mixer clients.</summary>
internal sealed class StatusStream(EngineClient engine, AudioSettings settings) : BackgroundService
{
    private const int PendingSnapshotLimit = 1;
    private static readonly TimeSpan PollInterval = TimeSpan.FromMilliseconds(100);
    private static readonly TimeSpan SocketOperationTimeout = TimeSpan.FromSeconds(2);
    private static readonly byte[] Offline = "null"u8.ToArray();
    private static readonly JsonSerializerOptions JsonOptions = new(JsonSerializerDefaults.Web);
    private const string ConfigurationQuery = "configuration";
    private readonly ConcurrentDictionary<Channel<byte[]>, bool> subscribers = new();
    private readonly CpuLoadSampler cpuLoad = new();

    protected override async Task ExecuteAsync(CancellationToken stoppingToken)
    {
        using var timer = new PeriodicTimer(PollInterval);
        while (await timer.WaitForNextTickAsync(stoppingToken))
        {
            if (subscribers.IsEmpty) continue;

            var status = await engine.GetStatusAsync(stoppingToken);
            var configuration = settings.Version();
            var payload = status is not null
                ? JsonSerializer.SerializeToUtf8Bytes(
                    EngineStatusJson.Project(status, await cpuLoad.SampleAsync(stoppingToken), configuration), JsonOptions)
                : JsonSerializer.SerializeToUtf8Bytes(new { configuration }, JsonOptions);
            foreach (var (subscriber, includeOfflineConfiguration) in subscribers)
                subscriber.Writer.TryWrite(status is null && !includeOfflineConfiguration ? Offline : payload);
        }
    }

    /// <summary>Streams the latest status snapshot to one client until either side disconnects.</summary>
    public async Task ConnectAsync(HttpContext context)
    {
        if (!context.WebSockets.IsWebSocketRequest)
        {
            context.Response.StatusCode = StatusCodes.Status400BadRequest;
            return;
        }

        var origin = context.Request.Headers.Origin.ToString();
        if (origin.Length > 0 && !origin.Equals(
            $"{context.Request.Scheme}://{context.Request.Host}", StringComparison.OrdinalIgnoreCase))
        {
            context.Response.StatusCode = StatusCodes.Status403Forbidden;
            return;
        }

        using var socket = await context.WebSockets.AcceptWebSocketAsync();
        using var lifetime = CancellationTokenSource.CreateLinkedTokenSource(context.RequestAborted);
        // Meter snapshots expire quickly. Slow clients only need the latest one.
        var queue = Channel.CreateBounded<byte[]>(new BoundedChannelOptions(PendingSnapshotLimit)
        {
            FullMode = BoundedChannelFullMode.DropOldest,
            SingleReader = true,
        });
        subscribers.TryAdd(queue, context.Request.Query[ConfigurationQuery] == "1");
        var receive = socket.ReceiveAsync(new byte[1].AsMemory(), lifetime.Token).AsTask();
        var send = SendUpdates(socket, queue.Reader, lifetime.Token);

        try
        {
            await await Task.WhenAny(receive, send);
        }
        catch (Exception ex) when (ex is WebSocketException or OperationCanceledException or IOException)
        {
            // A disconnected tab only affects its own stream.
        }
        finally
        {
            subscribers.TryRemove(queue, out _);
            await lifetime.CancelAsync();
            try
            {
                await Task.WhenAll(receive, send);
            }
            catch (Exception ex) when (ex is WebSocketException or OperationCanceledException or IOException)
            {
                // Socket shutdown can interrupt either outstanding operation.
            }
            if (socket.State == WebSocketState.CloseReceived)
            {
                using var closeTimeout = new CancellationTokenSource(SocketOperationTimeout);
                try
                {
                    await socket.CloseOutputAsync(WebSocketCloseStatus.NormalClosure, null, closeTimeout.Token);
                }
                catch (Exception ex) when (ex is WebSocketException or OperationCanceledException or IOException)
                {
                    // The client may already have closed its side of the connection.
                }
            }
        }
    }

    private static async Task SendUpdates(WebSocket socket, ChannelReader<byte[]> queue, CancellationToken token)
    {
        await foreach (var payload in queue.ReadAllAsync(token))
        {
            using var timeout = CancellationTokenSource.CreateLinkedTokenSource(token);
            timeout.CancelAfter(SocketOperationTimeout);
            await socket.SendAsync(payload.AsMemory(), WebSocketMessageType.Text, true, timeout.Token);
        }
    }
}
