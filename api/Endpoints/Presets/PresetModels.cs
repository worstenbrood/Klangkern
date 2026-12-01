using Wire = Klangkern.Control;

namespace Klangkern.Api.Endpoints;

internal sealed record PresetSections(bool Audio, bool Mixer, bool Effects)
{
    public bool HasSelection() => Audio || Mixer || Effects;
}

internal sealed record PresetSave(string? Name, bool Audio, bool Mixer, bool Effects)
{
    public PresetSections Sections => new(Audio, Mixer, Effects);
}

internal sealed record PresetSummary(Guid Id, string Name, DateTimeOffset SavedAt, PresetSections Sections);

internal sealed record SavedPreset(string Name, DateTimeOffset SavedAt, AudioSettings.AudioSelection? Audio,
    MixerPreset? Mixer, EffectsPreset? Effects)
{
    public PresetSummary Describe(Guid id) =>
        new(id, Name, SavedAt, new(Audio is not null, Mixer is not null, Effects is not null));
}

internal sealed record PresetInput(float Gain, string Port);
internal sealed record PresetOutput(float Volume, bool Mute, bool Solo, uint Source, string Port,
    float Low, float Mid, float High);
internal sealed record PresetOutputEffect(uint Effect, float Drive);

internal static class PresetChannelCounts
{
    public static int CaptureChannelCount(this Wire.Status status) => Math.Min(status.CapturePorts.Count, status.Channels.Count);
    public static int PlaybackChannelCount(this Wire.Status status) => Math.Min(status.PlaybackPorts.Count, status.Channels.Count);
}

internal sealed record MixerPreset(string DeviceProfile, PresetInput[] Inputs, PresetOutput[] Outputs)
{
    public static MixerPreset Capture(Wire.Status status) => new(status.DeviceProfile,
        status.Channels.Take(status.CaptureChannelCount()).Select(channel =>
            new PresetInput(channel.Gain, channel.CapturePort)).ToArray(),
        status.Channels.Take(status.PlaybackChannelCount()).Select(channel =>
            new PresetOutput(channel.Volume, channel.Mute, channel.Solo,
                channel.Source <= status.CaptureChannelCount() ? channel.Source : 0, channel.PlaybackPort,
                channel.Low, channel.Mid, channel.High)).ToArray());
}

internal sealed record EffectsPreset(int CaptureChannels, PresetOutputEffect[] Outputs, EffectRack? Rack)
{
    public static EffectsPreset Capture(Wire.Status status) => new(status.CaptureChannelCount(),
        status.Channels.Take(status.PlaybackChannelCount())
            .Select(channel => new PresetOutputEffect(channel.Effect, channel.EffectDrive)).ToArray(),
        status.EffectRack is { } rack ? new EffectRack(0,
            rack.Slots.Select(slot => new EffectRackSlot(checked((int)slot.Kind), (int)slot.Sources,
                slot.Bypass, slot.Parameters.ToArray(), slot.HasWet ? slot.Wet : null)).ToArray(),
            rack.Routes.Select(route => (int)route).ToArray()) : null);
}
