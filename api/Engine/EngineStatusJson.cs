using Klangkern.Control;
using Klangkern.Api.Endpoints;

namespace Klangkern.Api.Engine;

/// <summary>Converts a typed engine snapshot into the public mixer JSON contract.</summary>
internal static class EngineStatusJson
{
    public static object Project(Status status, double? cpuLoadPercent = null,
        AudioSettings.ConfigurationVersion? configuration = null) => new
    {
        status.SampleRate, status.BufferSize,
        CaptureBits = status.HasCaptureBits ? (uint?)status.CaptureBits : null,
        PlaybackBits = status.HasPlaybackBits ? (uint?)status.PlaybackBits : null,
        status.Xruns,
        DeviceProfile = status.HasDeviceProfile ? status.DeviceProfile : null,
        status.CapturePorts, status.PlaybackPorts,
        Channels = status.Channels.Select(channel => new
        {
            channel.Id, channel.Gain, channel.Volume, channel.Mute, channel.Solo, channel.Source,
            channel.InputPeak, channel.Peak, channel.Low, channel.Mid, channel.High,
            PhysicalConnected = channel.HasPhysicalConnected ? (bool?)channel.PhysicalConnected : null,
            CapturePort = channel.HasCapturePort ? channel.CapturePort : null,
            PlaybackPort = channel.HasPlaybackPort ? channel.PlaybackPort : null,
        }),
        EffectRack = status.EffectRack is { } rack ? new
        {
            rack.Revision,
            Slots = rack.Slots.Select(slot => new { slot.Kind, slot.Sources, slot.Bypass, slot.Parameters,
                Wet = slot.HasWet ? (float?)slot.Wet : null,
                RightSources = slot.HasRightSources ? (uint?)slot.RightSources : null }),
            rack.Routes,
        } : null,
        EffectPlugins = status.EffectPlugins.Select(plugin => new
        {
            plugin.Kind, plugin.Id, plugin.Name, plugin.Format,
            Inputs = plugin.Inputs.Select(bus => new { bus.Name, bus.Channels }),
            Outputs = plugin.Outputs.Select(bus => new { bus.Name, bus.Channels }),
            Parameters = plugin.Parameters.Select(parameter => new
            {
                parameter.Id, parameter.Name, parameter.Type, parameter.Min, parameter.Max, parameter.HostBypass,
                @default = parameter.DefaultValue, parameter.Step, parameter.Unit,
            }),
        }),
        status.Vst3AvailableKinds, status.Vst3UnavailableSlots,
        cpuLoadPercent, configuration,
    };
}
