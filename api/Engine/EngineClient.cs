using System.Net.Sockets;
using System.Text.Json;

namespace Klangkern.Api.Engine;

/// <summary>Sends one line-delimited command per Unix socket connection to the native engine.</summary>
internal sealed class EngineClient(string socketPath)
{
    private static readonly TimeSpan RequestTimeout = TimeSpan.FromSeconds(2);

    /// <summary>Returns the engine response, or null if a complete response could not be read.</summary>
    public async Task<JsonElement?> SendAsync(string command, CancellationToken cancellationToken)
    {
        try
        {
            using var timeout = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
            timeout.CancelAfter(RequestTimeout);

            using var socket = new Socket(AddressFamily.Unix, SocketType.Stream, ProtocolType.Unspecified);
            await socket.ConnectAsync(new UnixDomainSocketEndPoint(socketPath), timeout.Token);

            using var stream = new NetworkStream(socket);
            using var writer = new StreamWriter(stream) { AutoFlush = true };
            using var reader = new StreamReader(stream);

            await writer.WriteLineAsync(command.AsMemory(), timeout.Token);
            var response = await reader.ReadLineAsync(timeout.Token);
            if (response is null)
                return null;

            using var document = JsonDocument.Parse(response);
            return document.RootElement.Clone();
        }
        catch (Exception exception) when (
            exception is IOException or SocketException or OperationCanceledException or JsonException)
        {
            return null;
        }
    }
}
