using System.Diagnostics;
using System.Text.Json;
using Klangkern.Api.Engine;
using Wire = Klangkern.Control;

namespace Klangkern.Api.Endpoints;

internal sealed partial class AudioSettings
{
    private const int MaximumPresetNameLength = 80;
    private const string RuntimeFile = "audio-runtime.json";
    private static readonly TimeSpan AudioSwitchTimeout = TimeSpan.FromSeconds(25);
    private static readonly TimeSpan AudioSwitchPollInterval = TimeSpan.FromMilliseconds(150);

    public async Task<IResult> ListPresetsAsync(CancellationToken token)
    {
        try
        {
            var presets = (await LoadConfigurationAsync(token)).Presets ?? new();
            return Results.Ok(presets.Select(entry => entry.Value.Describe(entry.Key))
                .OrderByDescending(entry => entry.SavedAt).ToArray());
        }
        catch (Exception exception) when (IsConfigurationFailure(exception))
        {
            return PresetProblem("Could not read the presets.", StatusCodes.Status503ServiceUnavailable);
        }
    }

    public async Task<IResult> SavePresetAsync(EngineClient engine, PresetSave request, CancellationToken token)
    {
        var name = request.Name?.Trim();
        if (string.IsNullOrEmpty(name) || name.Length > MaximumPresetNameLength || name.Any(char.IsControl)
            || !request.Sections.HasSelection())
            return PresetProblem("Enter a preset name and select at least one section.", StatusCodes.Status400BadRequest);

        await writes.WaitAsync(token);
        try
        {
            var configuration = await LoadConfigurationAsync(token);
            var device = configuration.Device;
            if (request.Audio && device is null)
                return PresetProblem("Select an audio device before saving its settings.", StatusCodes.Status409Conflict);

            var status = request.Mixer || request.Effects ? await engine.GetStatusAsync(token) : null;
            if ((request.Mixer || request.Effects) && status is null)
                return PresetProblem("The audio engine must be online to save the mixer or effects.", StatusCodes.Status503ServiceUnavailable);
            if (request.Audio && status is not null)
            {
                var runtime = await ReadAsync<AudioRuntime>(RuntimeFile, token);
                if (status.DeviceProfile != device!.Id || (runtime is not null
                    && (runtime.Active != device.Id || !SameAudio(device, runtime.LastGood))))
                    return PresetProblem("Wait until the selected audio device is active.", StatusCodes.Status409Conflict);
            }

            var preset = new SavedPreset(name, DateTimeOffset.UtcNow,
                request.Audio ? new(device!.Id, device.SampleRate, device.BufferSize, device.BitDepth) : null,
                request.Mixer ? MixerPreset.Capture(status!) : null,
                request.Effects ? EffectsPreset.Capture(status!) : null);
            var id = Guid.NewGuid();
            var presets = configuration.Presets ?? new();
            presets.Add(id, preset);
            await WriteConfigurationAsync(configuration with { Presets = presets }, token);
            Interlocked.Increment(ref presetsVersion);
            return Results.Created("/api/presets", preset.Describe(id));
        }
        catch (Exception exception) when (IsConfigurationFailure(exception))
        {
            return PresetProblem("Could not save the preset.", StatusCodes.Status503ServiceUnavailable);
        }
        finally { writes.Release(); }
    }

    public async Task<IResult> RemovePresetAsync(Guid id, CancellationToken token)
    {
        await writes.WaitAsync(token);
        try
        {
            var configuration = await LoadConfigurationAsync(token);
            if (configuration.Presets?.Remove(id) != true) return Results.NoContent();

            await WriteConfigurationAsync(configuration, token);
            Interlocked.Increment(ref presetsVersion);
            return Results.NoContent();
        }
        catch (Exception exception) when (IsConfigurationFailure(exception))
        {
            return PresetProblem("Could not remove the preset.", StatusCodes.Status503ServiceUnavailable);
        }
        finally { writes.Release(); }
    }

    public async Task<IResult> LoadPresetAsync(EngineClient engine, Guid id, PresetSections sections, CancellationToken token)
    {
        if (!sections.HasSelection())
            return PresetProblem("Select at least one section to load.", StatusCodes.Status400BadRequest);
        await writes.WaitAsync(token);
        try
        {
            var configuration = await LoadConfigurationAsync(token);
            if (configuration.Presets is null || !configuration.Presets.TryGetValue(id, out var preset))
                return Results.NotFound();
            if ((sections.Audio && preset.Audio is null) || (sections.Mixer && preset.Mixer is null)
                || (sections.Effects && preset.Effects is null))
                return PresetProblem("The preset does not contain every selected section.", StatusCodes.Status400BadRequest);

            return await ApplyPresetAsync(engine, configuration, sections.Audio ? preset.Audio : null,
                sections.Mixer ? preset.Mixer : null, sections.Effects ? preset.Effects : null, token);
        }
        catch (PresetConflict conflict)
        {
            return PresetProblem(conflict.Message, StatusCodes.Status409Conflict);
        }
        catch (Exception exception) when (IsConfigurationFailure(exception))
        {
            return PresetProblem("Could not access the preset configuration.", StatusCodes.Status503ServiceUnavailable);
        }
        finally { writes.Release(); }
    }

    private async Task<IResult> ApplyPresetAsync(EngineClient engine, AudioConfiguration original,
        AudioSelection? audio, MixerPreset? mixer, EffectsPreset? effects, CancellationToken token)
    {
        var runtime = await ReadAsync<AudioRuntime>(RuntimeFile, token);
        var device = audio is null ? null : ResolvePresetDevice(audio);
        var switchAudio = device is not null && (!SameAudio(device, original.Device)
            || (runtime is not null && (runtime.Active != device.Id || !SameAudio(device, runtime.LastGood))));
        if (switchAudio && runtime is null)
            throw new PresetConflict("Start the audio launcher before loading a different audio configuration.");

        if (!switchAudio && mixer is null && effects is null)
            return Results.Ok(new { ok = true });

        var before = await engine.GetStatusAsync(token);
        if (before is null && (!switchAudio || mixer is not null || effects is not null))
            throw new PresetConflict("Wait until the audio engine is online.");
        if (!switchAudio && runtime is not null
            && (runtime.Active is null || runtime.Active != before!.DeviceProfile || runtime.Active != original.Device?.Id
                || !SameAudio(runtime.LastGood, original.Device)))
            throw new PresetConflict("Wait until the selected audio settings are active.");
        if (switchAudio && mixer is not null && mixer.DeviceProfile != device!.Id)
            throw new PresetConflict("The mixer preset belongs to a different audio device.");

        var settings = original;
        var presetEngine = new PresetEngine(engine);
        var wroteConfiguration = false;
        var attemptedControls = false;
        try
        {
            token.ThrowIfCancellationRequested();
            // Once application starts, finish or recover even if the browser disconnects.
            var current = before;
            if (switchAudio)
            {
                var requested = device! with { Revision = Guid.NewGuid() };
                settings = original with { Device = requested };
                await WriteConfigurationAsync(settings, CancellationToken.None);
                Interlocked.Increment(ref audioVersion);
                wroteConfiguration = true;
                var restarting = runtime?.Active != requested.Id || !SameAudio(requested, runtime.LastGood);
                current = await WaitForAudioAsync(engine, requested, requireRevision: restarting);

                if (before is not null && before.DeviceProfile == current.DeviceProfile)
                {
                    // A format change on the same card restarts JACK. Restore any unselected live sections.
                    mixer ??= MixerPreset.Capture(before);
                    effects ??= EffectsPreset.Capture(before);
                }
            }

            PresetEngine.Validate(current!, mixer, effects);
            if (mixer is not null || effects is not null)
            {
                attemptedControls = true;
                await presetEngine.ApplyAsync(current!, mixer, effects);
                if (runtime is not null)
                {
                    settings = WithPresetRouting(settings, current!.DeviceProfile, mixer, effects);
                    await WriteConfigurationAsync(settings, CancellationToken.None);
                    wroteConfiguration = true;
                }
                await presetEngine.RestoreMutesAsync(current!, mixer);
            }
            return Results.Ok(new { ok = true });
        }
        catch (Exception exception) when (exception is PresetConflict || IsConfigurationFailure(exception))
        {
            if ((wroteConfiguration || attemptedControls) && !await RecoverPresetAsync(engine, presetEngine,
                original, runtime?.LastGood, before, switchAudio && wroteConfiguration, wroteConfiguration,
                attemptedControls, mixer is not null, effects is not null))
                return PresetProblem("Could not finish loading or restore the previous preset state. Verify the mixer before unmuting.",
                    StatusCodes.Status503ServiceUnavailable);
            return exception is PresetConflict conflict
                ? PresetProblem(conflict.Message, StatusCodes.Status409Conflict)
                : PresetProblem("Could not save the loaded configuration.", StatusCodes.Status503ServiceUnavailable);
        }
    }

    private async Task<bool> RecoverPresetAsync(EngineClient engine, PresetEngine presetEngine, AudioConfiguration original,
        AudioDevice? previousDevice, Wire.Status? previous, bool switched, bool wroteConfiguration,
        bool attemptedControls, bool restoreMixer, bool restoreEffects)
    {
        try
        {
            if (wroteConfiguration)
            {
                await WriteConfigurationAsync(switched && previousDevice is not null
                    ? original with { Device = previousDevice with { Revision = Guid.NewGuid() } } : original, CancellationToken.None);
                if (switched) Interlocked.Increment(ref audioVersion);
            }
            if (previous is null || (!switched && !attemptedControls)) return true;

            var current = switched && previousDevice is not null
                ? await WaitForAudioAsync(engine, previousDevice, requireRevision: false)
                : await engine.GetStatusAsync(CancellationToken.None)
                    ?? throw new PresetConflict("The audio engine is unavailable.");
            var mixer = switched || restoreMixer ? MixerPreset.Capture(previous) : null;
            var effects = switched || restoreEffects ? EffectsPreset.Capture(previous) : null;
            PresetEngine.Validate(current, mixer, effects);
            await presetEngine.ApplyAsync(current, mixer, effects);
            await presetEngine.RestoreMutesAsync(current, mixer ?? MixerPreset.Capture(previous));
            return true;
        }
        catch (Exception exception) when (exception is PresetConflict || IsConfigurationFailure(exception))
        {
            try
            {
                if (await engine.GetStatusAsync(CancellationToken.None) is { } current)
                    await presetEngine.MuteAsync(current);
            }
            catch (PresetConflict) { }
            return false;
        }
    }

    private async Task<Wire.Status> WaitForAudioAsync(EngineClient engine, AudioDevice device, bool requireRevision,
        Guid? vst3Revision = null)
    {
        var start = Stopwatch.GetTimestamp();
        AudioRuntime? runtime;
        do
        {
            runtime = await ReadAsync<AudioRuntime>(RuntimeFile, CancellationToken.None);
            if (runtime?.Active == device.Id && SameAudio(device, runtime.LastGood)
                && (!requireRevision || runtime.LastGood?.Revision == device.Revision)
                && (vst3Revision is null || runtime.Vst3Revision == vst3Revision)
                && await engine.GetStatusAsync(CancellationToken.None) is { } status
                && status.DeviceProfile == device.Id && status.SampleRate == device.SampleRate
                && status.BufferSize == device.BufferSize)
                return status;
            await Task.Delay(AudioSwitchPollInterval);
        }
        while (Stopwatch.GetElapsedTime(start) < AudioSwitchTimeout);

        throw new PresetConflict(runtime?.Error ?? "The preset audio configuration did not become active.");
    }

    private static AudioDevice ResolvePresetDevice(AudioSelection audio)
    {
        var device = DiscoverDevices().Find(candidate => candidate.Id == audio.Id);
        if (device is null || audio.SampleRate is not int sampleRate || !SampleRates.Contains(sampleRate)
            || audio.BufferSize is not int bufferSize || !BufferSizes.Contains(bufferSize)
            || audio.BitDepth is not int bitDepth || !BitDepths.Contains(bitDepth))
            throw new PresetConflict("The audio device or format saved in the preset is unavailable.");
        return device with { SampleRate = sampleRate, BufferSize = bufferSize, BitDepth = bitDepth };
    }

    private static bool SameAudio(AudioDevice? left, AudioDevice? right) => left is not null && right is not null
        && (left.Id, left.SampleRate, left.BufferSize, left.BitDepth) == (right.Id, right.SampleRate, right.BufferSize, right.BitDepth);

    private static AudioConfiguration WithPresetRouting(AudioConfiguration configuration, string device,
        MixerPreset? mixer, EffectsPreset? effects)
    {
        var patchbays = new Dictionary<string, Dictionary<string, JsonElement>>(configuration.Patchbays ?? new());
        var devicePatchbays = new Dictionary<string, JsonElement>(patchbays.GetValueOrDefault(device) ?? new());
        patchbays[device] = devicePatchbays;
        if (mixer is not null)
        {
            var mixerRoutes = mixer.Outputs.Select((output, index) => (output, index))
                .ToDictionary(entry => entry.index + 1, entry => entry.output.Source);
            devicePatchbays["mixer"] = JsonSerializer.SerializeToElement(new { OutputSources = mixerRoutes }, JsonOptions);
            var profiles = new Dictionary<string, PortProfile>(configuration.PortProfiles ?? new());
            profiles[device] = new PortProfile(PortNames(mixer.Inputs.Select(input => input.Port)),
                PortNames(mixer.Outputs.Select(output => output.Port)));
            configuration = configuration with { PortProfiles = profiles };
        }
        if (effects is not null)
        {
            var outputs = effects.Outputs.Select((output, index) => (output, index)).ToArray();
            devicePatchbays["effects"] = JsonSerializer.SerializeToElement(new
            {
                OutputEffects = outputs.ToDictionary(entry => entry.index + 1, entry => entry.output.Effect),
                OutputDrive = outputs.ToDictionary(entry => entry.index + 1, entry => entry.output.Drive),
            }, JsonOptions);
            if (effects.Rack is { } rack)
                devicePatchbays["effectRack"] = JsonSerializer.SerializeToElement(new { rack.Slots, rack.Routes }, JsonOptions);
        }
        return configuration with { Patchbays = patchbays };
    }

    private static Dictionary<int, string> PortNames(IEnumerable<string> names) =>
        names.Select((name, index) => (name, index)).ToDictionary(entry => entry.index + 1, entry => entry.name);

    private static bool IsConfigurationFailure(Exception exception) =>
        exception is IOException or UnauthorizedAccessException or JsonException;

    private static IResult PresetProblem(string detail, int statusCode) => Results.Problem(detail, statusCode: statusCode);
}
