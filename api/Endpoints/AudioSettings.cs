using System.Text.Json;
using System.Text.RegularExpressions;
using Klangkern.Api.Engine;
using Wire = Klangkern.Control;

namespace Klangkern.Api.Endpoints;

internal sealed partial class AudioSettings(string directory)
{
    private static readonly JsonSerializerOptions JsonOptions = new(JsonSerializerDefaults.Web);
    private static readonly Regex PcmLine = new(@"^(\d+)-(\d+):\s*([^:]+)", RegexOptions.Compiled);
    private static readonly Regex CardId = new(@"\A[A-Za-z0-9_]+\z", RegexOptions.Compiled);
    private static readonly Regex LegacyPortLine = new(@"^(capture|playback) ([1-8]) (.+)$", RegexOptions.Compiled);
    private const string ConfigurationName = "audio-config.json";
    private const int DefaultSampleRate = 48000;
    private const int DefaultBufferSize = 256;
    private static readonly int[] SampleRates = [44100, 48000, 88200, 96000, 176400, 192000];
    private static readonly int[] BufferSizes = [64, 128, 256, 512, 1024, 2048];
    private static readonly int[] BitDepths = [0, 16, 32];
    private readonly SemaphoreSlim writes = new(1, 1);
    private long audioVersion;
    private long presetsVersion;

    internal ConfigurationVersion Version()
    {
        var runtime = DateTime.MinValue;
        try { runtime = File.GetLastWriteTimeUtc(Path.Combine(directory, RuntimeFile)); }
        catch (Exception exception) when (IsConfigurationFailure(exception)) { }
        return new(Interlocked.Read(ref audioVersion), Interlocked.Read(ref presetsVersion), runtime);
    }

    internal readonly record struct ConfigurationVersion(long Audio, long Presets, DateTime Runtime);

    public async Task<IResult> GetAsync(CancellationToken token)
    {
        var configuration = await LoadConfigurationAsync(token);
        var device = configuration.Device;
        var runtime = await ReadAsync<AudioRuntime>(RuntimeFile, token);
        return Results.Ok(new
        {
            devices = DiscoverDevices(),
            selected = device?.Id,
            sampleRate = device?.SampleRate ?? DefaultSampleRate,
            bufferSize = device?.BufferSize ?? DefaultBufferSize,
            bitDepth = device?.BitDepth ?? 0,
            options = new { sampleRates = SampleRates, bufferSizes = BufferSizes, bitDepths = BitDepths },
            vst3Directory = configuration.Vst3?.Directory ?? runtime?.Vst3Directory ?? Path.Combine(directory, DefaultVst3Directory),
            runtime,
        });
    }

    public async Task<IResult> SaveAsync(AudioSelection selection, CancellationToken token)
    {
        var device = DiscoverDevices().Find(candidate => candidate.Id == selection.Id);
        if (device is null)
            return Results.BadRequest();

        await writes.WaitAsync(token);
        try
        {
            var configuration = await LoadConfigurationAsync(token);
            var sampleRate = selection.SampleRate ?? configuration.Device?.SampleRate ?? DefaultSampleRate;
            var bufferSize = selection.BufferSize ?? configuration.Device?.BufferSize ?? DefaultBufferSize;
            var bitDepth = selection.BitDepth ?? configuration.Device?.BitDepth ?? 0;
            if (!SampleRates.Contains(sampleRate) || !BufferSizes.Contains(bufferSize) || !BitDepths.Contains(bitDepth))
                return Results.BadRequest();

            var selected = device with
            {
                Revision = Guid.NewGuid(), SampleRate = sampleRate, BufferSize = bufferSize, BitDepth = bitDepth,
            };
            await WriteConfigurationAsync(configuration with { Device = selected }, token);
            Interlocked.Increment(ref audioVersion);
            return Results.Ok(new { selected = device.Id, sampleRate, bufferSize, bitDepth });
        }
        catch (Exception exception) when (exception is IOException or UnauthorizedAccessException or JsonException)
        {
            return Results.Problem("Could not save the audio device.", statusCode: 503);
        }
        finally
        {
            writes.Release();
        }
    }

    /// <summary>Serializes live controls with preset application and settings changes.</summary>
    public async Task<IResult> SendControlAsync(EngineClient engine, Wire.ChannelUpdate update, CancellationToken token)
    {
        await writes.WaitAsync(token);
        try { return await MixerEndpoints.SendRouteAsync(engine, update, token); }
        finally { writes.Release(); }
    }

    /// <summary>Changes and saves a route for the active audio device.</summary>
    public async Task<IResult> SaveRouteAsync(EngineClient engine, Wire.ChannelUpdate update, CancellationToken token)
    {
        await writes.WaitAsync(token);
        try
        {
            var configuration = await LoadConfigurationAsync(token);
            var runtime = await ReadAsync<AudioRuntime>("audio-runtime.json", token);
            if (runtime is null)
                return await MixerEndpoints.SendRouteAsync(engine, update, token);
            if (runtime.Active is not string active || active != configuration.Device?.Id)
                return Results.Problem("Wait until the selected audio device is active.", statusCode: 409);

            var status = await engine.GetStatusAsync(token);
            if (status is null || status.DeviceProfile != active)
                return Results.Problem("The audio device is changing. Try again.", statusCode: 409);

            var channels = status.Channels;
            var channel = channels.FirstOrDefault(entry => entry.Id == update.Channel);
            if (channel is null)
                return Results.BadRequest();
            var control = update.Control;
            var id = (int)update.Channel;
            var prior = PreviousRoute(channel, control);
            var result = await engine.UpdateAsync(update, CancellationToken.None);
            if (result?.Ack is null)
                return MixerEndpoints.RouteResult(result);

            if (update.ValueCase is Wire.ChannelUpdate.ValueOneofCase.Selection or Wire.ChannelUpdate.ValueOneofCase.Level)
            {
                var patchbays = configuration.Patchbays ?? new();
                if (!patchbays.TryGetValue(active, out var devicePatchbays))
                    patchbays[active] = devicePatchbays = new();
                var routing = channels.ToDictionary(
                    entry => (int)entry.Id, entry => RouteNumber(PreviousRoute(entry, control)));
                routing[id] = RouteNumber(update);
                if (control == Wire.Control.Source)
                    devicePatchbays["mixer"] = JsonSerializer.SerializeToElement(new MixerPatchbay(routing), JsonOptions);
                else
                {
                    var effectSettings = devicePatchbays.TryGetValue("effects", out var existing)
                        && existing.ValueKind == JsonValueKind.Object
                        ? existing.EnumerateObject().ToDictionary(property => property.Name, property => property.Value)
                        : new Dictionary<string, JsonElement>();
                    effectSettings[control == Wire.Control.Effect ? "outputEffects" : "outputDrive"] =
                        JsonSerializer.SerializeToElement(routing, JsonOptions);
                    devicePatchbays["effects"] = JsonSerializer.SerializeToElement(effectSettings, JsonOptions);
                }
                configuration = configuration with { Patchbays = patchbays };
            }
            else
            {
                var profiles = configuration.PortProfiles ?? new();
                profiles.TryGetValue(active, out var previousPorts);
                var capture = previousPorts?.Capture ?? new();
                var playback = previousPorts?.Playback ?? new();
                (control == Wire.Control.CapturePort ? capture : playback)[id] = update.Port;
                profiles[active] = new PortProfile(capture, playback);
                configuration = configuration with { PortProfiles = profiles };
            }
            try
            {
                // Once the engine has changed a route, finish writing even if the tab disconnects.
                await WriteConfigurationAsync(configuration, CancellationToken.None);
            }
            catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
            {
                await engine.UpdateAsync(prior, CancellationToken.None);
                return Results.Problem("Could not save the route on the Pi.", statusCode: 503);
            }
            return MixerEndpoints.RouteResult(result);
        }
        catch (Exception exception) when (exception is IOException or UnauthorizedAccessException or JsonException)
        {
            return Results.Problem("Could not read the audio configuration.", statusCode: 503);
        }
        finally
        {
            writes.Release();
        }
    }

    private static JsonElement RouteNumber(Wire.ChannelUpdate update) =>
        update.ValueCase == Wire.ChannelUpdate.ValueOneofCase.Level
            ? JsonSerializer.SerializeToElement(update.Level) : JsonSerializer.SerializeToElement(update.Selection);

    private static Wire.ChannelUpdate PreviousRoute(Wire.ChannelStatus channel, Wire.Control control)
    {
        var update = new Wire.ChannelUpdate { Channel = channel.Id, Control = control };
        switch (control)
        {
            case Wire.Control.Source: update.Selection = channel.Source; break;
            case Wire.Control.Effect: update.Selection = channel.Effect; break;
            case Wire.Control.EffectDrive: update.Level = channel.EffectDrive; break;
            case Wire.Control.CapturePort: update.Port = channel.CapturePort; break;
            case Wire.Control.PlaybackPort: update.Port = channel.PlaybackPort; break;
        }
        return update;
    }

    /// <summary>Applies an entire rack and saves it in the active device's patchbays.</summary>
    public async Task<IResult> SaveRackAsync(EngineClient engine, EffectRack rack, CancellationToken token)
    {
        await writes.WaitAsync(token);
        try
        {
            var configuration = await LoadConfigurationAsync(token);
            var runtime = await ReadAsync<AudioRuntime>("audio-runtime.json", token);
            if (runtime is null)
                return MixerEndpoints.RouteResult(await engine.UpdateRackAsync(rack.ToWire(), token));

            var status = await engine.GetStatusAsync(token);
            if (runtime.Active is not string active || active != configuration.Device?.Id
                || status is null || status.DeviceProfile != active)
                return Results.Problem("Wait until the selected audio device is active.", statusCode: 409);

            if (status.EffectRack is not { } prior)
                return Results.Problem("This engine does not support the effects rack.", statusCode: 409);

            var result = await engine.UpdateRackAsync(rack.ToWire(), CancellationToken.None);
            if (result?.Ack is not { HasRevision: true } ack)
                return MixerEndpoints.RouteResult(result);

            var patchbays = configuration.Patchbays ?? new();
            if (!patchbays.TryGetValue(active, out var devicePatchbays))
                patchbays[active] = devicePatchbays = new();
            devicePatchbays["effectRack"] = JsonSerializer.SerializeToElement(new { rack.Slots, rack.Routes }, JsonOptions);
            try
            {
                await WriteConfigurationAsync(configuration with { Patchbays = patchbays }, CancellationToken.None);
            }
            catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
            {
                prior.Revision = ack.Revision;
                await engine.UpdateRackAsync(prior, CancellationToken.None);
                return Results.Problem("Could not save the effects rack on the Pi.", statusCode: 503);
            }
            return MixerEndpoints.RouteResult(result);
        }
        catch (Exception exception) when (exception is IOException or UnauthorizedAccessException or JsonException)
        {
            return Results.Problem("Could not read the audio configuration.", statusCode: 503);
        }
        finally
        {
            writes.Release();
        }
    }

    private async Task<AudioConfiguration> LoadConfigurationAsync(CancellationToken token)
    {
        try
        {
            await using var stream = File.OpenRead(Path.Combine(directory, ConfigurationName));
            return await JsonSerializer.DeserializeAsync<AudioConfiguration>(stream, JsonOptions, token)
                ?? throw new JsonException("Missing audio configuration");
        }
        catch (FileNotFoundException) { }
        catch (DirectoryNotFoundException) { }

        var profiles = new Dictionary<string, PortProfile>();
        if (Directory.Exists(directory))
        {
            foreach (var path in Directory.EnumerateFiles(directory, "hardware-ports.*.conf"))
            {
                var name = Path.GetFileNameWithoutExtension(path)["hardware-ports.".Length..];
                var ports = new PortProfile(new(), new());
                foreach (var line in await File.ReadAllLinesAsync(path, token))
                {
                    var match = LegacyPortLine.Match(line);
                    if (match.Success && JsonSerializer.Deserialize<string>(match.Groups[3].Value) is string port)
                        (match.Groups[1].Value == "capture" ? ports.Capture : ports.Playback)[int.Parse(match.Groups[2].Value)] = port;
                }
                profiles[name] = ports;
            }
        }
        return new AudioConfiguration(await ReadAsync<AudioDevice>("audio-device.json", token), profiles);
    }

    private async Task WriteConfigurationAsync(AudioConfiguration configuration, CancellationToken token)
    {
        var temporary = Path.Combine(directory, $"audio-config.{Guid.NewGuid():N}.tmp");
        try
        {
            Directory.CreateDirectory(directory);
            await using (var stream = new FileStream(temporary, FileMode.CreateNew, FileAccess.Write))
                await JsonSerializer.SerializeAsync(stream, configuration, JsonOptions, token);

            File.Move(temporary, Path.Combine(directory, ConfigurationName), overwrite: true);
        }
        finally
        {
            try { File.Delete(temporary); }
            catch (Exception exception) when (exception is IOException or UnauthorizedAccessException) { }
        }
    }

    /// <summary>Reads ALSA PCM capabilities without opening or probing any hardware stream.</summary>
    private static List<AudioDevice> DiscoverDevices()
    {
        var devices = new List<AudioDevice>();
        try
        {
            foreach (var line in File.ReadLines("/proc/asound/pcm"))
            {
                var match = PcmLine.Match(line);
                if (!match.Success || !int.TryParse(match.Groups[1].Value, out var card)
                    || !int.TryParse(match.Groups[2].Value, out var pcm))
                    continue;

                var id = File.ReadAllText($"/proc/asound/card{card}/id").Trim();
                if (!CardId.IsMatch(id))
                    continue;

                var capture = line.Contains(": capture ", StringComparison.Ordinal);
                var playback = line.Contains(": playback ", StringComparison.Ordinal);
                if (capture || playback)
                    devices.Add(new AudioDevice($"{id}-{pcm}", $"hw:{id},{pcm}", match.Groups[3].Value.Trim(), capture, playback));
            }
        }
        catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
        {
            // ALSA may be unavailable, or a card may disappear during enumeration.
        }
        return devices;
    }

    private async Task<T?> ReadAsync<T>(string name, CancellationToken token) where T : class
    {
        try
        {
            await using var stream = File.OpenRead(Path.Combine(directory, name));
            return await JsonSerializer.DeserializeAsync<T>(stream, JsonOptions, token);
        }
        catch (Exception exception) when (exception is IOException or UnauthorizedAccessException or JsonException)
        {
            return null;
        }
    }

    internal sealed record AudioSelection(string? Id, int? SampleRate, int? BufferSize, int? BitDepth);
    private sealed record AudioDevice(string Id, string Pcm, string Label, bool Capture, bool Playback,
        Guid? Revision = null, int SampleRate = DefaultSampleRate, int BufferSize = DefaultBufferSize, int BitDepth = 0);
    private sealed record AudioRuntime(string? Active, string? Error, AudioDevice? LastGood,
        string? Vst3Directory = null, Guid? Vst3Revision = null, string? Vst3Error = null);
    private sealed record AudioConfiguration(AudioDevice? Device, Dictionary<string, PortProfile>? PortProfiles,
        Dictionary<string, Dictionary<string, JsonElement>>? Patchbays = null, Dictionary<Guid, SavedPreset>? Presets = null,
        Vst3Configuration? Vst3 = null);
    private sealed record PortProfile(Dictionary<int, string> Capture, Dictionary<int, string> Playback);
    private sealed record MixerPatchbay(Dictionary<int, JsonElement> OutputSources);
}
