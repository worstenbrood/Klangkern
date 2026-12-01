using Klangkern.Api.Endpoints;
using Klangkern.Api.Engine;
using Klangkern.Api.Streaming;

const string socketPathVariable = "KLANGKERN_SOCKET";
const string defaultSocketDirectory = ".klangkern";
const string defaultSocketName = "engine.sock";

var builder = WebApplication.CreateBuilder(args);
var settingsDirectory = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), defaultSocketDirectory);
var socketPath = Environment.GetEnvironmentVariable(socketPathVariable)
    ?? Path.Combine(settingsDirectory, defaultSocketName);

builder.Services.AddSingleton(new EngineClient(socketPath));
builder.Services.AddSingleton(new AudioSettings(settingsDirectory));
builder.Services.AddSingleton<StatusStream>();
builder.Services.AddHostedService(services => services.GetRequiredService<StatusStream>());

var app = builder.Build();
app.UseWebSockets();
app.UseDefaultFiles();
app.UseStaticFiles();
var audioSettings = app.Services.GetRequiredService<AudioSettings>();
app.MapMixerEndpoints(audioSettings);
app.MapGet("/api/settings/audio", (CancellationToken token) => audioSettings.GetAsync(token));
app.MapPut("/api/settings/audio", (AudioSettings.AudioSelection selection, CancellationToken token) =>
    audioSettings.SaveAsync(selection, token));
app.MapPut("/api/settings/vst3", (AudioSettings.Vst3Folder folder, EngineClient engine, CancellationToken token) =>
    audioSettings.SaveVst3FolderAsync(engine, folder, token));
var presets = app.MapGroup("/api/presets");
presets.MapGet("", (CancellationToken token) => audioSettings.ListPresetsAsync(token));
presets.MapPost("", (PresetSave preset, EngineClient engine, CancellationToken token) =>
    audioSettings.SavePresetAsync(engine, preset, token));
presets.MapDelete("/{id:guid}", (Guid id, CancellationToken token) => audioSettings.RemovePresetAsync(id, token));
presets.MapPost("/{id:guid}/load", (Guid id, PresetSections sections, EngineClient engine, CancellationToken token) =>
    audioSettings.LoadPresetAsync(engine, id, sections, token));

// Keep deep links scoped to the web views so missing API routes and assets still return 404.
string[] webViews = ["/mixer", "/mixer/patchbay", "/effects", "/effects/patchbay", "/presets", "/settings"];
foreach (var view in webViews)
    app.MapFallbackToFile(view, "index.html");

app.Run();
