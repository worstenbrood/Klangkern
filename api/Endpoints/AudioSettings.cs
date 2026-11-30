using System.Text.Json;
using System.Text.RegularExpressions;
using Klangkern.Api.Engine;

namespace Klangkern.Api.Endpoints;

internal sealed class AudioSettings(string directory)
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

    public async Task<IResult> GetAsync(CancellationToken token)
    {
        var device = (await LoadConfigurationAsync(token)).Device;
        return Results.Ok(new
        {
            devices = DiscoverDevices(),
            selected = device?.Id,
            sampleRate = device?.SampleRate ?? DefaultSampleRate,
            bufferSize = device?.BufferSize ?? DefaultBufferSize,
            bitDepth = device?.BitDepth ?? 0,
            options = new { sampleRates = SampleRates, bufferSizes = BufferSizes, bitDepths = BitDepths },
            runtime = await ReadAsync<AudioRuntime>("audio-runtime.json", token),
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

    /// <summary>Changes and saves a route for the active audio device.</summary>
    public async Task<IResult> SaveRouteAsync(EngineClient engine, int id, string command, string value, CancellationToken token)
    {
        await writes.WaitAsync(token);
        try
        {
            var configuration = await LoadConfigurationAsync(token);
            var runtime = await ReadAsync<AudioRuntime>("audio-runtime.json", token);
            if (runtime is null)
                return await MixerEndpoints.SendRouteAsync(engine, $"{command} {id} {value}", token);
            if (runtime.Active is not string active || active != configuration.Device?.Id)
                return Results.Problem("Wait until the selected audio device is active.", statusCode: 409);

            var status = await engine.SendAsync("status", token);
            if (status is null || !status.Value.TryGetProperty("deviceProfile", out var profile)
                || profile.GetString() != active)
                return Results.Problem("The audio device is changing. Try again.", statusCode: 409);

            var channels = status.Value.GetProperty("channels");
            if (id < 1 || id > channels.GetArrayLength())
                return Results.BadRequest();
            if (!channels[id - 1].TryGetProperty(command, out var previous))
                return Results.Problem("This engine does not support the requested route.", statusCode: 409);
            var patchCommand = command is "source" or "effect" or "effectDrive";
            var prior = patchCommand ? previous.GetRawText() : previous.GetString() ?? "";
            var result = await engine.SendAsync($"{command} {id} {value}", CancellationToken.None);
            if (result is null || !result.Value.TryGetProperty("ok", out var accepted) || accepted.ValueKind != JsonValueKind.True)
                return MixerEndpoints.RouteResult(result);

            if (patchCommand)
            {
                var patchbays = configuration.Patchbays ?? new();
                if (!patchbays.TryGetValue(active, out var devicePatchbays))
                    patchbays[active] = devicePatchbays = new();
                var routing = channels.EnumerateArray().ToDictionary(
                    channel => channel.GetProperty("id").GetInt32(), channel => channel.GetProperty(command));
                using var numericValue = JsonDocument.Parse(value);
                routing[id] = numericValue.RootElement;
                if (command == "source")
                    devicePatchbays["mixer"] = JsonSerializer.SerializeToElement(new MixerPatchbay(routing), JsonOptions);
                else
                {
                    var effectSettings = devicePatchbays.TryGetValue("effects", out var existing)
                        && existing.ValueKind == JsonValueKind.Object
                        ? existing.EnumerateObject().ToDictionary(property => property.Name, property => property.Value)
                        : new Dictionary<string, JsonElement>();
                    effectSettings[command == "effect" ? "outputEffects" : "outputDrive"] =
                        JsonSerializer.SerializeToElement(routing, JsonOptions);
                    devicePatchbays["effects"] = JsonSerializer.SerializeToElement(effectSettings, JsonOptions);
                }
                configuration = configuration with { Patchbays = patchbays };
            }
            else
            {
                if (!configuration.PortProfiles.TryGetValue(active, out var ports))
                    configuration.PortProfiles[active] = ports = new PortProfile(new(), new());
                (command == "capturePort" ? ports.Capture : ports.Playback)[id] = value;
            }
            try
            {
                // Once the engine has changed a route, finish writing even if the tab disconnects.
                await WriteConfigurationAsync(configuration, CancellationToken.None);
            }
            catch (Exception exception) when (exception is IOException or UnauthorizedAccessException)
            {
                await engine.SendAsync($"{command} {id} {prior}", CancellationToken.None);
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

    /// <summary>Applies an entire rack and saves it in the active device's patchbays.</summary>
    public async Task<IResult> SaveRackAsync(EngineClient engine, EffectRack rack, CancellationToken token)
    {
        await writes.WaitAsync(token);
        try
        {
            var configuration = await LoadConfigurationAsync(token);
            var runtime = await ReadAsync<AudioRuntime>("audio-runtime.json", token);
            if (runtime is null)
                return await MixerEndpoints.SendRouteAsync(engine, rack.Command(rack.Revision), token);

            var status = await engine.SendAsync("status", token);
            if (runtime.Active is not string active || active != configuration.Device?.Id
                || status is null || !status.Value.TryGetProperty("deviceProfile", out var profile)
                || profile.GetString() != active)
                return Results.Problem("Wait until the selected audio device is active.", statusCode: 409);

            if (!status.Value.TryGetProperty("effectRack", out var previous)
                || previous.Deserialize<EffectRack>(JsonOptions) is not { } prior || !prior.IsValid())
                return Results.Problem("This engine does not support the effects rack.", statusCode: 409);

            var result = await engine.SendAsync(rack.Command(rack.Revision), CancellationToken.None);
            if (result is not JsonElement reply || !reply.TryGetProperty("revision", out var revision))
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
                await engine.SendAsync(prior.Command(revision.GetUInt32()), CancellationToken.None);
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
    private sealed record AudioRuntime(string? Active, string? Error);
    private sealed record AudioConfiguration(AudioDevice? Device, Dictionary<string, PortProfile> PortProfiles,
        Dictionary<string, Dictionary<string, JsonElement>>? Patchbays = null);
    private sealed record PortProfile(Dictionary<int, string> Capture, Dictionary<int, string> Playback);
    private sealed record MixerPatchbay(Dictionary<int, JsonElement> OutputSources);
}
