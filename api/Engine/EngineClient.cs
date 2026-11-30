using System.Buffers;
using System.Buffers.Binary;
using System.Net.Sockets;
using Google.Protobuf;
using Klangkern.Control;

namespace Klangkern.Api.Engine;

/// <summary>Exchanges one length-prefixed Protobuf request and reply per Unix socket connection.</summary>
internal sealed class EngineClient(string socketPath)
{
    private const int PrefixSize = sizeof(uint);
    private const int MaximumFrameSize = 256 * 1024;
    private static readonly TimeSpan RequestTimeout = TimeSpan.FromSeconds(2);
    private static readonly Request StatusRequest = new() { Status = new StatusQuery() };

    public async Task<Status?> GetStatusAsync(CancellationToken token) =>
        (await SendAsync(StatusRequest, token))?.Status;

    public Task<Reply?> UpdateAsync(ChannelUpdate update, CancellationToken token) =>
        SendAsync(new Request { Channel = update }, token);

    public Task<Reply?> UpdateRackAsync(Rack rack, CancellationToken token) =>
        SendAsync(new Request { Rack = rack }, token);

    private async Task<Reply?> SendAsync(Request request, CancellationToken cancellationToken)
    {
        var length = request.CalculateSize();
        if (length is <= 0 or > MaximumFrameSize) return null;
        try
        {
            using var timeout = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
            timeout.CancelAfter(RequestTimeout);
            using var socket = new Socket(AddressFamily.Unix, SocketType.Stream, ProtocolType.Unspecified);
            await socket.ConnectAsync(new UnixDomainSocketEndPoint(socketPath), timeout.Token);
            using var stream = new NetworkStream(socket);
            var frame = ArrayPool<byte>.Shared.Rent(PrefixSize + length);
            try
            {
                BinaryPrimitives.WriteUInt32BigEndian(frame.AsSpan(0, PrefixSize), (uint)length);
                request.WriteTo(frame.AsSpan(PrefixSize, length));
                await stream.WriteAsync(frame.AsMemory(0, PrefixSize + length), timeout.Token);
                await stream.ReadExactlyAsync(frame.AsMemory(0, PrefixSize), timeout.Token);
                var replyLength = BinaryPrimitives.ReadUInt32BigEndian(frame.AsSpan(0, PrefixSize));
                if (replyLength is 0 or > MaximumFrameSize) return null;
                var reply = ArrayPool<byte>.Shared.Rent((int)replyLength);
                try
                {
                    await stream.ReadExactlyAsync(reply.AsMemory(0, (int)replyLength), timeout.Token);
                    return Reply.Parser.ParseFrom(reply, 0, (int)replyLength);
                }
                finally
                {
                    ArrayPool<byte>.Shared.Return(reply);
                }
            }
            finally
            {
                ArrayPool<byte>.Shared.Return(frame);
            }
        }
        catch (Exception exception) when (exception is IOException or SocketException or OperationCanceledException)
        {
            return null;
        }
    }
}
