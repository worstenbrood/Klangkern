using System.Globalization;
using System.Text.Json;
using Klangkern.Api.Engine;
using Klangkern.Api.Streaming;

namespace Klangkern.Api.Endpoints;

internal static class MixerEndpoints
{
    private const int FirstChannel = 1;
    private const int ChannelCount = 8;
    private const int DisconnectedSource = 0;
    private const float MinimumGain = 0f;
    private const float MaximumGain = 2f;
    private const float MinimumVolume = 0f;
    private const float MaximumVolume = 1f;
    private const float MinimumEqDb = -12f;
    private const float MaximumEqDb = 12f;
    private static readonly string[] EqBands = ["low", "mid", "high"];
    private const string OutputActiveReason = "output_active";

    /// <summary>Registers the existing HTTP controls and the WebSocket status endpoint.</summary>
    public static void MapMixerEndpoints(this WebApplication app)
    {
        var engine = app.Services.GetRequiredService<EngineClient>();
        var statusStream = app.Services.GetRequiredService<StatusStream>();

        app.MapGet("/api/status/ws", (HttpContext context) => statusStream.ConnectAsync(context));
        app.MapGet("/api/status", () => SendAsync(engine, "status"));

        var channels = app.MapGroup("/api/channels/{id:int}");
        channels.MapPut("/gain", (int id, Gain body) =>
            IsChannel(id) && float.IsFinite(body.Value) && body.Value is >= MinimumGain and <= MaximumGain
                ? SendAsync(engine, $"gain {id} {body.Value.ToString(CultureInfo.InvariantCulture)}")
                : Task.FromResult(Results.BadRequest()));

        channels.MapPut("/volume", (int id, Volume body) =>
            IsChannel(id) && float.IsFinite(body.Value) && body.Value is >= MinimumVolume and <= MaximumVolume
                ? SendAsync(engine, $"volume {id} {body.Value.ToString(CultureInfo.InvariantCulture)}")
                : Task.FromResult(Results.BadRequest()));

        channels.MapPut("/mute", (int id, Mute body) =>
            IsChannel(id)
                ? SendAsync(engine, $"mute {id} {(body.Value ? 1 : 0)}")
                : Task.FromResult(Results.BadRequest()));

        channels.MapPut("/solo", (int id, Solo body) =>
            IsChannel(id) && body.Value is bool value
                ? SendAsync(engine, $"solo {id} {(value ? 1 : 0)}")
                : Task.FromResult(Results.BadRequest()));

        channels.MapPut("/source", (int id, Source body, CancellationToken token) =>
            SetSourceAsync(engine, id, body, token));

        foreach (var band in EqBands)
        {
            channels.MapPut($"/{band}", (int id, Eq body) =>
                IsChannel(id) && body.Value is >= MinimumEqDb and <= MaximumEqDb
                    ? SendAsync(engine, $"{band} {id} {body.Value.Value.ToString(CultureInfo.InvariantCulture)}")
                    : Task.FromResult(Results.BadRequest()));
        }
    }

    private static bool IsChannel(int id) => id is >= FirstChannel and <= ChannelCount;

    private static async Task<IResult> SendAsync(EngineClient engine, string command) =>
        await engine.SendAsync(command, CancellationToken.None) is JsonElement result
            ? Results.Json(result)
            : EngineUnavailable();

    private static async Task<IResult> SetSourceAsync(EngineClient engine, int id, Source body, CancellationToken token)
    {
        if (!IsChannel(id) || body.Value is not int source || source is < DisconnectedSource or > ChannelCount)
            return Results.BadRequest();

        var result = await engine.SendAsync($"source {id} {source}", token);
        if (result is null)
            return EngineUnavailable();

        if (result.Value.TryGetProperty("reason", out var reason) && reason.GetString() == OutputActiveReason)
        {
            return Results.Problem(
                "Mute this output before changing its source.", statusCode: StatusCodes.Status409Conflict);
        }

        return Results.Json(result.Value);
    }

    private static IResult EngineUnavailable() =>
        Results.Problem("Audio engine unavailable", statusCode: StatusCodes.Status503ServiceUnavailable);

    private sealed record Gain(float Value);
    private sealed record Volume(float Value);
    private sealed record Mute(bool Value);
    private sealed record Solo(bool? Value);
    private sealed record Source(int? Value);
    private sealed record Eq(float? Value);
}
