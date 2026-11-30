using System.Net.Sockets;
using System.Globalization;
using System.Text.Json;
var builder = WebApplication.CreateBuilder(args);
var path = Environment.GetEnvironmentVariable("KLANGKERN_SOCKET") ?? Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), ".klangkern", "engine.sock");
builder.Services.AddSingleton<EngineRequest>(ReadEngine);
builder.Services.AddSingleton<StatusStream>();
builder.Services.AddHostedService(services => services.GetRequiredService<StatusStream>());
var app = builder.Build();
app.UseWebSockets();
app.UseDefaultFiles(); app.UseStaticFiles();
async Task<JsonElement?> ReadEngine(string command, CancellationToken token) {
 try {
 using var timeout = CancellationTokenSource.CreateLinkedTokenSource(token);
 timeout.CancelAfter(TimeSpan.FromSeconds(2));
 using var socket = new Socket(AddressFamily.Unix, SocketType.Stream, ProtocolType.Unspecified);
 await socket.ConnectAsync(new UnixDomainSocketEndPoint(path), timeout.Token);
 using var stream = new NetworkStream(socket);
 using var writer = new StreamWriter(stream) { AutoFlush = true };
 using var reader = new StreamReader(stream);
 await writer.WriteLineAsync(command.AsMemory(), timeout.Token);
 var response = await reader.ReadLineAsync(timeout.Token);
 if(response is null) return null;
 using var doc = JsonDocument.Parse(response);
 return doc.RootElement.Clone();
 } catch(Exception e) when(e is IOException or SocketException or OperationCanceledException or JsonException) { return null; }
}
async Task<IResult> Send(string command) =>
    await ReadEngine(command, CancellationToken.None) is JsonElement result
        ? Results.Json(result)
        : Results.Problem("Audio engine unavailable", statusCode: 503);
var statusStream = app.Services.GetRequiredService<StatusStream>();
app.MapGet("/api/status/ws", (HttpContext context) => statusStream.Connect(context));
app.MapGet("/api/status", () => Send("status"));
app.MapPut("/api/channels/{id:int}/gain", (int id, Gain body) => id is >=1 and <=8 && float.IsFinite(body.Value) && body.Value is >=0 and <=2 ? Send($"gain {id} {body.Value.ToString(CultureInfo.InvariantCulture)}") : Task.FromResult(Results.BadRequest()));
app.MapPut("/api/channels/{id:int}/volume", (int id, Volume body) => id is >=1 and <=8 && float.IsFinite(body.Value) && body.Value is >=0 and <=1 ? Send($"volume {id} {body.Value.ToString(CultureInfo.InvariantCulture)}") : Task.FromResult(Results.BadRequest()));
app.MapPut("/api/channels/{id:int}/mute", (int id, Mute body) => id is >=1 and <=8 ? Send($"mute {id} {(body.Value ? 1 : 0)}") : Task.FromResult(Results.BadRequest()));
app.MapPut("/api/channels/{id:int}/solo", (int id, Solo body) => id is >=1 and <=8 && body.Value is bool value ? Send($"solo {id} {(value ? 1 : 0)}") : Task.FromResult(Results.BadRequest()));
app.MapPut("/api/channels/{id:int}/source", async Task<IResult> (int id, Source body, CancellationToken token) =>
{
    if (id is < 1 or > 8 || body.Value is not int source || source is < 0 or > 8)
        return Results.BadRequest();
    var result = await ReadEngine($"source {id} {source}", token);
    if (result is null) return Results.Problem("Audio engine unavailable", statusCode: 503);
    if (result.Value.TryGetProperty("reason", out var reason) && reason.GetString() == "output_active")
        return Results.Problem("Mute this output before changing its source.", statusCode: 409);
    return Results.Json(result.Value);
});
app.Run();
record Gain(float Value);
record Volume(float Value);
record Mute(bool Value);
record Solo(bool? Value);
record Source(int? Value);
delegate Task<JsonElement?> EngineRequest(string command, CancellationToken token);
