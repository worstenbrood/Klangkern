using System.Globalization;
using System.Text.Json;
using Klangkern.Api.Engine;
using Klangkern.Api.Streaming;

namespace Klangkern.Api.Endpoints;

internal static class MixerEndpoints
{
    private const int FirstChannel = 1;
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
    public static void MapMixerEndpoints(this WebApplication app, AudioSettings audioSettings)
    {
        var engine = app.Services.GetRequiredService<EngineClient>();
        var statusStream = app.Services.GetRequiredService<StatusStream>();

        app.MapGet("/api/status/ws", (HttpContext context) => statusStream.ConnectAsync(context));
        app.MapGet("/api/status", () => SendAsync(engine, "status"));
        app.MapPut("/api/effects/rack", (EffectRack rack, CancellationToken token) =>
            rack.IsValid() ? audioSettings.SaveRackAsync(engine, rack, token)
                : Task.FromResult(Results.BadRequest()));

        var channels = app.MapGroup("/api/channels/{id:int}");
        channels.MapPut("/gain", (int id, Gain body) =>
            HasChannelId(id) && float.IsFinite(body.Value) && body.Value is >= MinimumGain and <= MaximumGain
                ? SendAsync(engine, $"gain {id} {body.Value.ToString(CultureInfo.InvariantCulture)}")
                : Task.FromResult(Results.BadRequest()));

        channels.MapPut("/volume", (int id, Volume body) =>
            HasChannelId(id) && float.IsFinite(body.Value) && body.Value is >= MinimumVolume and <= MaximumVolume
                ? SendAsync(engine, $"volume {id} {body.Value.ToString(CultureInfo.InvariantCulture)}")
                : Task.FromResult(Results.BadRequest()));

        channels.MapPut("/mute", (int id, Mute body) =>
            HasChannelId(id)
                ? SendAsync(engine, $"mute {id} {(body.Value ? 1 : 0)}")
                : Task.FromResult(Results.BadRequest()));

        channels.MapPut("/solo", (int id, Solo body) =>
            HasChannelId(id) && body.Value is bool value
                ? SendAsync(engine, $"solo {id} {(value ? 1 : 0)}")
                : Task.FromResult(Results.BadRequest()));

        channels.MapPut("/source", (int id, Source body, CancellationToken token) =>
            SetSourceAsync(audioSettings, engine, id, body, token));
        channels.MapPut("/effect", (int id, Effect body, CancellationToken token) =>
            HasChannelId(id) && body.Value is 0 or 1
                ? audioSettings.SaveRouteAsync(engine, id, "effect",
                    body.Value.Value.ToString(CultureInfo.InvariantCulture), token)
                : Task.FromResult(Results.BadRequest()));
        channels.MapPut("/effectDrive", (int id, EffectDrive body, CancellationToken token) =>
            HasChannelId(id) && body.Value is >= 0 and <= 10
                ? audioSettings.SaveRouteAsync(engine, id, "effectDrive",
                    body.Value.Value.ToString(CultureInfo.InvariantCulture), token)
                : Task.FromResult(Results.BadRequest()));
        channels.MapPut("/physicalConnected", (int id, PhysicalConnection body, CancellationToken token) =>
            HasChannelId(id) && body.Value is bool connected
                ? SendRouteAsync(engine, $"physical {id} {(connected ? 1 : 0)}", token)
                : Task.FromResult(Results.BadRequest()));
        channels.MapPut("/capturePort", (int id, HardwarePort body, CancellationToken token) =>
            SetHardwarePortAsync(audioSettings, engine, id, "capturePort", body, token));
        channels.MapPut("/playbackPort", (int id, HardwarePort body, CancellationToken token) =>
            SetHardwarePortAsync(audioSettings, engine, id, "playbackPort", body, token));

        foreach (var band in EqBands)
        {
            channels.MapPut($"/{band}", (int id, Eq body) =>
                HasChannelId(id) && body.Value is >= MinimumEqDb and <= MaximumEqDb
                    ? SendAsync(engine, $"{band} {id} {body.Value.Value.ToString(CultureInfo.InvariantCulture)}")
                    : Task.FromResult(Results.BadRequest()));
        }
    }

    private static bool HasChannelId(int id) => id >= FirstChannel;

    private static async Task<IResult> SendAsync(EngineClient engine, string command) =>
        RouteResult(await engine.SendAsync(command, CancellationToken.None));

    private static Task<IResult> SetSourceAsync(
        AudioSettings audioSettings, EngineClient engine, int id, Source body, CancellationToken token) =>
        HasChannelId(id) && body.Value is int source && source >= DisconnectedSource
            ? audioSettings.SaveRouteAsync(engine, id, "source", source.ToString(CultureInfo.InvariantCulture), token)
            : Task.FromResult(Results.BadRequest());

    private static Task<IResult> SetHardwarePortAsync(
        AudioSettings audioSettings, EngineClient engine, int id, string command, HardwarePort body, CancellationToken token)
    {
        const int maximumPortNameBytes = 512;
        if (!HasChannelId(id) || body.Value is not string port || port.Any(char.IsControl)
            || System.Text.Encoding.UTF8.GetByteCount(port) > maximumPortNameBytes)
            return Task.FromResult(Results.BadRequest());

        return audioSettings.SaveRouteAsync(engine, id, command, port, token);
    }

    internal static async Task<IResult> SendRouteAsync(EngineClient engine, string command, CancellationToken token) =>
        RouteResult(await engine.SendAsync(command, token));

    internal static IResult RouteResult(JsonElement? result)
    {
        if (result is null)
            return EngineUnavailable();

        if (result.Value.TryGetProperty("reason", out var reason))
        {
            var code = reason.GetString();
            if (code == "channel_unavailable")
                return Results.Problem("This channel is unavailable on the active audio device.", statusCode: 400);
            var message = code switch
            {
                OutputActiveReason => "Mute this output before changing its routing.",
                "mute_pending" => "The output is still ramping to silence. Try again.",
                "playback_unavailable" => "The matching physical JACK port is unavailable.",
                "hardware_port_unavailable" => "That physical JACK port is unavailable.",
                "hardware_settings_write_failed" => "Could not save the hardware port selection on the Pi.",
                "capture_in_use" => "Mute all outputs fed by this input before changing its hardware port.",
                "jack_connection_failed" => "JACK could not change the connection.",
                "invalid_rack" => "Check plugin parameters, use existing jacks and avoid feedback loops.",
                "stale_rack" => "The rack changed. Try again with the latest settings.",
                "vst3_unavailable" => "No free VST3 worker is available for this effect.",
                _ => null
            };
            if (message is not null)
                return Results.Problem(message, statusCode: StatusCodes.Status409Conflict);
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
    private sealed record Effect(int? Value);
    private sealed record EffectDrive(float? Value);
    private sealed record PhysicalConnection(bool? Value);
    private sealed record HardwarePort(string? Value);
    private sealed record Eq(float? Value);
}
