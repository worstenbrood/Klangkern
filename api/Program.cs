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
builder.Services.AddSingleton<StatusStream>();
builder.Services.AddHostedService(services => services.GetRequiredService<StatusStream>());

var app = builder.Build();
app.UseWebSockets();
app.UseDefaultFiles();
app.UseStaticFiles();
var audioSettings = new AudioSettings(settingsDirectory);
app.MapMixerEndpoints(audioSettings);
app.MapGet("/api/settings/audio", (CancellationToken token) => audioSettings.GetAsync(token));
app.MapPut("/api/settings/audio", (AudioSettings.AudioSelection selection, CancellationToken token) =>
    audioSettings.SaveAsync(selection, token));
app.Run();
