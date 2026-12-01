using System.Diagnostics;
using Klangkern.Api.Engine;
using Wire = Klangkern.Control;

namespace Klangkern.Api.Endpoints;

/// <summary>Applies preset controls using the engine's existing routing and mute checks.</summary>
internal sealed class PresetEngine(EngineClient engine)
{
    private static readonly TimeSpan MuteRetryDelay = TimeSpan.FromMilliseconds(20);
    private static readonly TimeSpan MuteTimeout = TimeSpan.FromSeconds(2);

    public static void Validate(Wire.Status current, MixerPreset? mixer, EffectsPreset? effects)
    {
        if (mixer is not null)
        {
            if (mixer.DeviceProfile != current.DeviceProfile || mixer.Inputs.Length != current.CaptureChannelCount()
                || mixer.Outputs.Length != current.PlaybackChannelCount())
                throw new PresetConflict("This mixer preset belongs to a different audio device or channel layout.");
            if (mixer.Inputs.Any(input => input.Port.Length > 0 && !current.CapturePorts.Contains(input.Port))
                || mixer.Outputs.Any(output => output.Port.Length > 0 && !current.PlaybackPorts.Contains(output.Port)))
                throw new PresetConflict("A physical port saved in this mixer preset is unavailable.");
        }

        if (effects is not null && (effects.CaptureChannels != current.CaptureChannelCount()
            || effects.Outputs.Length != current.PlaybackChannelCount()))
            throw new PresetConflict("This effects preset needs the same input and output channel counts.");
        if (effects?.Rack is { } rack)
        {
            if (current.EffectRack is null || !rack.IsValid())
                throw new PresetConflict("The saved effects rack is unavailable or invalid.");
            if ((rack with { Revision = current.EffectRack.Revision }).ToWire().Equals(current.EffectRack)) return;
            foreach (var group in rack.Slots!.Where(slot => slot.Kind != 0).GroupBy(slot => (uint)slot.Kind))
            {
                var plugin = current.EffectPlugins.FirstOrDefault(entry => entry.Kind == group.Key);
                if (plugin is null || (plugin.Format == "vst3"
                    && current.Vst3AvailableKinds.Count(kind => kind == group.Key) < group.Count()))
                    throw new PresetConflict("A plugin or instance required by this effects preset is unavailable.");
            }
        }
    }

    public async Task ApplyAsync(Wire.Status current, MixerPreset? mixer, EffectsPreset? effects)
    {
        var updates = Changes(current, mixer, effects).ToArray();
        var rack = effects?.Rack is { } saved && current.EffectRack is { } live
            ? (saved with { Revision = live.Revision }).ToWire() : null;
        if (updates.Length == 0 && (rack is null || rack.Equals(current.EffectRack))) return;

        await SetMutesAsync(current, _ => true);
        foreach (var update in updates)
            await SendAsync(() => engine.UpdateAsync(update, CancellationToken.None));
        if (rack is not null && !rack.Equals(current.EffectRack))
            await SendAsync(() => engine.UpdateRackAsync(rack, CancellationToken.None));
    }

    public Task RestoreMutesAsync(Wire.Status previous, MixerPreset? mixer) =>
        SetMutesAsync(previous, index => mixer?.Outputs[index].Mute ?? previous.Channels[index].Mute);

    public Task MuteAsync(Wire.Status current) => SetMutesAsync(current, _ => true);

    private async Task SetMutesAsync(Wire.Status status, Func<int, bool> mute)
    {
        for (var index = 0; index < status.PlaybackChannelCount(); index++)
        {
            var update = new Wire.ChannelUpdate
                { Channel = status.Channels[index].Id, Control = Wire.Control.Mute, Enabled = mute(index) };
            await SendAsync(() => engine.UpdateAsync(update, CancellationToken.None));
        }
    }

    private static async Task SendAsync(Func<Task<Wire.Reply?>> send)
    {
        var start = Stopwatch.GetTimestamp();
        while (true)
        {
            var reply = await send();
            if (reply?.Ack is not null) return;
            if (reply?.Error is not (Wire.Error.OutputActive or Wire.Error.MutePending or Wire.Error.CaptureInUse)
                || Stopwatch.GetElapsedTime(start) >= MuteTimeout)
                throw new PresetConflict(MixerEndpoints.RouteErrorMessage(reply));
            await Task.Delay(MuteRetryDelay);
        }
    }

    private static IEnumerable<Wire.ChannelUpdate> Changes(Wire.Status current, MixerPreset? mixer, EffectsPreset? effects)
    {
        if (mixer is not null)
        {
            for (var index = 0; index < mixer.Inputs.Length; index++)
            {
                var input = mixer.Inputs[index];
                var live = current.Channels[index];
                if (input.Gain != live.Gain) yield return Level(live.Id, Wire.Control.Gain, input.Gain);
                if (input.Port != live.CapturePort)
                    yield return new() { Channel = live.Id, Control = Wire.Control.CapturePort, Port = input.Port };
            }
        }

        for (var index = 0; index < current.PlaybackChannelCount(); index++)
        {
            var live = current.Channels[index];
            if (mixer is not null)
            {
                var output = mixer.Outputs[index];
                if (output.Volume != live.Volume) yield return Level(live.Id, Wire.Control.Volume, output.Volume);
                if (output.Low != live.Low) yield return Level(live.Id, Wire.Control.Low, output.Low);
                if (output.Mid != live.Mid) yield return Level(live.Id, Wire.Control.Mid, output.Mid);
                if (output.High != live.High) yield return Level(live.Id, Wire.Control.High, output.High);
                if (output.Solo != live.Solo)
                    yield return new() { Channel = live.Id, Control = Wire.Control.Solo, Enabled = output.Solo };
                if (output.Source != live.Source)
                    yield return new() { Channel = live.Id, Control = Wire.Control.Source, Selection = output.Source };
                if (output.Port != live.PlaybackPort)
                    yield return new() { Channel = live.Id, Control = Wire.Control.PlaybackPort, Port = output.Port };
            }

            if (effects is not null)
            {
                var effect = effects.Outputs[index];
                if (effect.Effect != live.Effect)
                    yield return new() { Channel = live.Id, Control = Wire.Control.Effect, Selection = effect.Effect };
                if (effect.Drive != live.EffectDrive) yield return Level(live.Id, Wire.Control.EffectDrive, effect.Drive);
            }
        }
    }

    private static Wire.ChannelUpdate Level(uint id, Wire.Control control, float value) =>
        new() { Channel = id, Control = control, Level = value };
}

internal sealed class PresetConflict(string message) : Exception(message);
