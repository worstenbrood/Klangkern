using Klangkern.Api.Engine;
using Klangkern.Api.Streaming;
using Wire = Klangkern.Control;

namespace Klangkern.Api.Endpoints;

internal static class MixerEndpoints
{
    private const int FirstChannel = 1;
    private const int DisconnectedSource = 0;
    private const float MinimumGain = 0f;
    private const float MaximumGain = 2f;
    private const float MinimumVolume = 0f;
    private const float MaximumVolume = 1.4125375446f; // 10^(3 dB / 20)
    private const float MinimumEqDb = -12f;
    private const float MaximumEqDb = 12f;
    private static readonly (string Path, Wire.Control Control)[] EqBands =
        [("low", Wire.Control.Low), ("mid", Wire.Control.Mid), ("high", Wire.Control.High)];

    /// <summary>Registers the existing HTTP controls and the WebSocket status endpoint.</summary>
    public static void MapMixerEndpoints(this WebApplication app, AudioSettings audioSettings)
    {
        var engine = app.Services.GetRequiredService<EngineClient>();
        var statusStream = app.Services.GetRequiredService<StatusStream>();

        app.MapGet("/api/status/ws", (HttpContext context) => statusStream.ConnectAsync(context));
        app.MapGet("/api/status", async (CancellationToken token) =>
            await engine.GetStatusAsync(token) is { } status ? Results.Ok(EngineStatusJson.Project(status)) : EngineUnavailable());
        app.MapPut("/api/effects/rack", (EffectRack rack, CancellationToken token) =>
            rack.IsValid() ? audioSettings.SaveRackAsync(engine, rack, token)
                : Task.FromResult(Results.BadRequest()));

        var channels = app.MapGroup("/api/channels/{id:int}");
        channels.MapPut("/gain", (int id, Gain body, CancellationToken token) =>
            HasChannelId(id) && float.IsFinite(body.Value) && body.Value is >= MinimumGain and <= MaximumGain
                ? audioSettings.SendControlAsync(engine, new() { Channel = (uint)id, Control = Wire.Control.Gain, Level = body.Value }, token)
                : Task.FromResult(Results.BadRequest()));

        channels.MapPut("/volume", (int id, Volume body, CancellationToken token) =>
            HasChannelId(id) && float.IsFinite(body.Value) && body.Value is >= MinimumVolume and <= MaximumVolume
                ? audioSettings.SendControlAsync(engine, new() { Channel = (uint)id, Control = Wire.Control.Volume, Level = body.Value }, token)
                : Task.FromResult(Results.BadRequest()));

        channels.MapPut("/mute", (int id, Mute body, CancellationToken token) =>
            HasChannelId(id)
                ? audioSettings.SendControlAsync(engine, new() { Channel = (uint)id, Control = Wire.Control.Mute, Enabled = body.Value }, token)
                : Task.FromResult(Results.BadRequest()));

        channels.MapPut("/solo", (int id, Solo body, CancellationToken token) =>
            HasChannelId(id) && body.Value is bool value
                ? audioSettings.SendControlAsync(engine, new() { Channel = (uint)id, Control = Wire.Control.Solo, Enabled = value }, token)
                : Task.FromResult(Results.BadRequest()));

        channels.MapPut("/source", (int id, Source body, CancellationToken token) =>
            SetSourceAsync(audioSettings, engine, id, body, token));
        channels.MapPut("/effect", (int id, Effect body, CancellationToken token) =>
            HasChannelId(id) && body.Value is 0 or 1
                ? audioSettings.SaveRouteAsync(engine,
                    new() { Channel = (uint)id, Control = Wire.Control.Effect, Selection = (uint)body.Value.Value }, token)
                : Task.FromResult(Results.BadRequest()));
        channels.MapPut("/effectDrive", (int id, EffectDrive body, CancellationToken token) =>
            HasChannelId(id) && body.Value is >= 0 and <= 10
                ? audioSettings.SaveRouteAsync(engine,
                    new() { Channel = (uint)id, Control = Wire.Control.EffectDrive, Level = body.Value.Value }, token)
                : Task.FromResult(Results.BadRequest()));
        channels.MapPut("/physicalConnected", (int id, PhysicalConnection body, CancellationToken token) =>
            HasChannelId(id) && body.Value is bool connected
                ? audioSettings.SendControlAsync(engine, new() { Channel = (uint)id, Control = Wire.Control.Physical, Enabled = connected }, token)
                : Task.FromResult(Results.BadRequest()));
        channels.MapPut("/capturePort", (int id, HardwarePort body, CancellationToken token) =>
            SetHardwarePortAsync(audioSettings, engine, id, Wire.Control.CapturePort, body, token));
        channels.MapPut("/playbackPort", (int id, HardwarePort body, CancellationToken token) =>
            SetHardwarePortAsync(audioSettings, engine, id, Wire.Control.PlaybackPort, body, token));

        foreach (var (path, band) in EqBands)
        {
            channels.MapPut($"/{path}", (int id, Eq body, CancellationToken token) =>
                HasChannelId(id) && body.Value is >= MinimumEqDb and <= MaximumEqDb
                    ? audioSettings.SendControlAsync(engine, new() { Channel = (uint)id, Control = band, Level = body.Value.Value }, token)
                    : Task.FromResult(Results.BadRequest()));
        }
    }

    private static bool HasChannelId(int id) => id >= FirstChannel;

    private static Task<IResult> SetSourceAsync(
        AudioSettings audioSettings, EngineClient engine, int id, Source body, CancellationToken token) =>
        HasChannelId(id) && body.Value is int source && source >= DisconnectedSource
            ? audioSettings.SaveRouteAsync(engine,
                new() { Channel = (uint)id, Control = Wire.Control.Source, Selection = (uint)source }, token)
            : Task.FromResult(Results.BadRequest());

    private static Task<IResult> SetHardwarePortAsync(
        AudioSettings audioSettings, EngineClient engine, int id, Wire.Control control, HardwarePort body, CancellationToken token)
    {
        const int maximumPortNameBytes = 512;
        if (!HasChannelId(id) || body.Value is not string port || port.Any(char.IsControl)
            || System.Text.Encoding.UTF8.GetByteCount(port) > maximumPortNameBytes)
            return Task.FromResult(Results.BadRequest());

        return audioSettings.SaveRouteAsync(engine, new() { Channel = (uint)id, Control = control, Port = port }, token);
    }

    internal static async Task<IResult> SendRouteAsync(EngineClient engine, Wire.ChannelUpdate update,
        CancellationToken token = default) => RouteResult(await engine.UpdateAsync(update, token));

    internal static IResult RouteResult(Wire.Reply? result)
    {
        if (result is null) return EngineUnavailable();
        if (result.Ack is { } ack)
            return ack.HasRevision ? Results.Ok(new { ok = true, revision = ack.Revision }) : Results.Ok(new { ok = true });

        var statusCode = result.Error is Wire.Error.ChannelUnavailable or Wire.Error.InvalidRequest or Wire.Error.None
            ? StatusCodes.Status400BadRequest : StatusCodes.Status409Conflict;
        return Results.Problem(RouteErrorMessage(result), statusCode: statusCode);
    }

    internal static string RouteErrorMessage(Wire.Reply? result) =>
        result?.Error switch
        {
            null => "Audio engine unavailable.",
            Wire.Error.ChannelUnavailable => "This channel is unavailable on the active audio device.",
            Wire.Error.OutputActive => "Mute this output before changing its routing.",
            Wire.Error.MutePending => "The output is still ramping to silence. Try again.",
            Wire.Error.PlaybackUnavailable => "The matching physical JACK port is unavailable.",
            Wire.Error.HardwarePortUnavailable => "That physical JACK port is unavailable.",
            Wire.Error.HardwareSettingsWriteFailed => "Could not save the hardware port selection on the Pi.",
            Wire.Error.CaptureInUse => "Mute all outputs fed by this input before changing its hardware port.",
            Wire.Error.JackConnectionFailed => "JACK could not change the connection.",
            Wire.Error.InvalidRack => "Check plugin parameters, use existing jacks and avoid feedback loops.",
            Wire.Error.StaleRack => "The rack changed. Try again with the latest settings.",
            Wire.Error.Vst3Unavailable => "No free VST3 worker is available for this effect.",
            _ => "Invalid engine command.",
        };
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
