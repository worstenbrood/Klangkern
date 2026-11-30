using Klangkern.Api.Endpoints;
using Klangkern.Api.Engine;
using Klangkern.Api.Streaming;

const string socketPathVariable = "KLANGKERN_SOCKET";
const string defaultSocketDirectory = ".klangkern";
const string defaultSocketName = "engine.sock";

var builder = WebApplication.CreateBuilder(args);
var socketPath = Environment.GetEnvironmentVariable(socketPathVariable)
    ?? Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), defaultSocketDirectory, defaultSocketName);

builder.Services.AddSingleton(new EngineClient(socketPath));
builder.Services.AddSingleton<StatusStream>();
builder.Services.AddHostedService(services => services.GetRequiredService<StatusStream>());

var app = builder.Build();
app.UseWebSockets();
app.UseDefaultFiles();
app.UseStaticFiles();
app.MapMixerEndpoints();
app.Run();
