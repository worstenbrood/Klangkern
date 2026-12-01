using Klangkern.Api.Engine;

namespace Klangkern.Api.Endpoints;

internal sealed partial class AudioSettings
{
    private const string DefaultVst3Directory = "vst3";
    internal sealed record Vst3Folder(string? Directory);
    private sealed record Vst3Configuration(string Directory, Guid Revision);

    /// <summary>Saves the folder and asks the launcher to rescan it in a fresh audio session.</summary>
    public async Task<IResult> SaveVst3FolderAsync(EngineClient engine, Vst3Folder selection, CancellationToken token)
    {
        var path = selection.Directory;
        if (string.IsNullOrWhiteSpace(path) || path.Any(char.IsControl) || !Path.IsPathFullyQualified(path)
            || !Directory.Exists(path))
            return Results.Problem("Enter an existing absolute folder path on the Pi.", statusCode: StatusCodes.Status400BadRequest);
        var folder = Path.TrimEndingDirectorySeparator(Path.GetFullPath(path));
        if (folder == Path.GetPathRoot(folder))
            return Results.Problem("Choose a dedicated VST3 folder.", statusCode: StatusCodes.Status400BadRequest);

        await writes.WaitAsync(token);
        try
        {
            var configuration = await LoadConfigurationAsync(token);
            var device = configuration.Device;
            var runtime = await ReadAsync<AudioRuntime>(RuntimeFile, token);
            var before = device is not null && runtime?.Active == device.Id && SameAudio(device, runtime.LastGood)
                ? await engine.GetStatusAsync(token) : null;
            var scan = new Vst3Configuration(folder, Guid.NewGuid());
            await WriteConfigurationAsync(configuration with { Vst3 = scan }, token);
            Interlocked.Increment(ref audioVersion);

            if (device is null || before is null || before.DeviceProfile != device.Id)
                return Results.Ok(new { vst3Directory = folder, detail = "Saved. The launcher will scan this folder when audio starts." });

            try
            {
                var current = await WaitForAudioAsync(engine, device, requireRevision: false, vst3Revision: scan.Revision);
                var mixer = MixerPreset.Capture(before);
                PresetEngine.Validate(current, mixer, effects: null);
                await new PresetEngine(engine).ApplyAsync(current, mixer, effects: null);
                var applied = await ReadAsync<AudioRuntime>(RuntimeFile, CancellationToken.None);
                var detail = applied?.Vst3Error ?? "Scan finished. Outputs are muted.";
                return Results.Ok(new { vst3Directory = folder, detail });
            }
            catch (Exception exception) when (exception is PresetConflict || IsConfigurationFailure(exception))
            {
                return Results.Ok(new { vst3Directory = folder, detail = "Folder saved. Check audio status before unmuting." });
            }
        }
        catch (Exception exception) when (IsConfigurationFailure(exception))
        {
            return Results.Problem("Could not save the VST3 folder.", statusCode: StatusCodes.Status503ServiceUnavailable);
        }
        finally { writes.Release(); }
    }
}
