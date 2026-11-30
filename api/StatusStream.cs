using System.Collections.Concurrent;
using System.Net.WebSockets;
using System.Text;
using System.Threading.Channels;

sealed class StatusStream(EngineRequest request) : BackgroundService
{
    private static readonly byte[] Offline = "null"u8.ToArray();
    private readonly ConcurrentDictionary<Channel<byte[]>, byte> subscribers = new();

    protected override async Task ExecuteAsync(CancellationToken stoppingToken)
    {
        using var timer = new PeriodicTimer(TimeSpan.FromMilliseconds(100));
        while (await timer.WaitForNextTickAsync(stoppingToken))
        {
            if (subscribers.IsEmpty) continue;

            var status = await request("status", stoppingToken);
            var payload = status is null ? Offline : Encoding.UTF8.GetBytes(status.Value.GetRawText());
            foreach (var subscriber in subscribers.Keys)
                subscriber.Writer.TryWrite(payload);
        }
    }

    public async Task Connect(HttpContext context)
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
        var queue = Channel.CreateBounded<byte[]>(new BoundedChannelOptions(1)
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
            try { await Task.WhenAll(receive, send); }
            catch (Exception ex) when (ex is WebSocketException or OperationCanceledException or IOException) { }
            if (socket.State == WebSocketState.CloseReceived)
            {
                using var closeTimeout = new CancellationTokenSource(TimeSpan.FromSeconds(2));
                try { await socket.CloseOutputAsync(WebSocketCloseStatus.NormalClosure, null, closeTimeout.Token); }
                catch (Exception ex) when (ex is WebSocketException or OperationCanceledException or IOException) { }
            }
        }
    }

    private static async Task SendUpdates(WebSocket socket, ChannelReader<byte[]> queue, CancellationToken token)
    {
        await foreach (var payload in queue.ReadAllAsync(token))
        {
            using var timeout = CancellationTokenSource.CreateLinkedTokenSource(token);
            timeout.CancelAfter(TimeSpan.FromSeconds(2));
            await socket.SendAsync(payload.AsMemory(), WebSocketMessageType.Text, true, timeout.Token);
        }
    }
}
