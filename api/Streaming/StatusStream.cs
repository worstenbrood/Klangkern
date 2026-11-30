using System.Buffers;
using System.Collections.Concurrent;
using System.Net.WebSockets;
using System.Text.Json;
using System.Threading.Channels;
using Klangkern.Api.Engine;

namespace Klangkern.Api.Streaming;

/// <summary>Shares a single engine status poll across all connected mixer clients.</summary>
internal sealed class StatusStream(EngineClient engine) : BackgroundService
{
    private const int PendingSnapshotLimit = 1;
    private static readonly TimeSpan PollInterval = TimeSpan.FromMilliseconds(100);
    private static readonly TimeSpan SocketOperationTimeout = TimeSpan.FromSeconds(2);
    private static readonly byte[] Offline = "null"u8.ToArray();
    private readonly ConcurrentDictionary<Channel<byte[]>, byte> subscribers = new();
    private readonly CpuLoadSampler cpuLoad = new();

    protected override async Task ExecuteAsync(CancellationToken stoppingToken)
    {
        using var timer = new PeriodicTimer(PollInterval);
        while (await timer.WaitForNextTickAsync(stoppingToken))
        {
            if (subscribers.IsEmpty) continue;

            var status = await engine.SendAsync("status", stoppingToken);
            var payload = status is { ValueKind: JsonValueKind.Object } snapshot
                ? EncodeSnapshot(snapshot, await cpuLoad.SampleAsync(stoppingToken))
                : Offline;
            foreach (var subscriber in subscribers.Keys)
                subscriber.Writer.TryWrite(payload);
        }
    }

    private static byte[] EncodeSnapshot(JsonElement snapshot, double? cpuPercent)
    {
        var buffer = new ArrayBufferWriter<byte>();
        using var writer = new Utf8JsonWriter(buffer);
        writer.WriteStartObject();
        foreach (var property in snapshot.EnumerateObject())
            property.WriteTo(writer);

        if (cpuPercent is double value)
            writer.WriteNumber("cpuLoadPercent", value);
        else
            writer.WriteNull("cpuLoadPercent");

        writer.WriteEndObject();
        writer.Flush();
        return buffer.WrittenSpan.ToArray();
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
        subscribers.TryAdd(queue, 0);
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
