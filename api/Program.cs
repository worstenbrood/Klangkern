using System.Net.Sockets;
using System.Globalization;
using System.Text.Json;
var builder = WebApplication.CreateBuilder(args);
var app = builder.Build();
app.UseDefaultFiles(); app.UseStaticFiles();
var path = Environment.GetEnvironmentVariable("KLANGKERN_SOCKET") ?? Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), ".klangkern", "engine.sock");
async Task<IResult> Send(string command) {
 try {
 using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(2));
 using var socket = new Socket(AddressFamily.Unix, SocketType.Stream, ProtocolType.Unspecified);
 await socket.ConnectAsync(new UnixDomainSocketEndPoint(path), timeout.Token);
 using var stream = new NetworkStream(socket);
 using var writer = new StreamWriter(stream) { AutoFlush = true };
 using var reader = new StreamReader(stream);
 await writer.WriteLineAsync(command.AsMemory(), timeout.Token);
 var response = await reader.ReadLineAsync(timeout.Token);
 if(response is null) return Results.StatusCode(503);
 using var doc = JsonDocument.Parse(response);
 return Results.Json(doc.RootElement.Clone());
 } catch(Exception e) when(e is IOException or SocketException or OperationCanceledException or JsonException) { return Results.Problem("Audio engine unavailable",statusCode:503); }
}
app.MapGet("/api/status", () => Send("status"));
app.MapPut("/api/channels/{id:int}/gain", (int id, Gain body) => id is >=1 and <=8 && float.IsFinite(body.Value) && body.Value is >=0 and <=2 ? Send($"gain {id} {body.Value.ToString(CultureInfo.InvariantCulture)}") : Task.FromResult(Results.BadRequest()));
app.MapPut("/api/channels/{id:int}/volume", (int id, Volume body) => id is >=1 and <=8 && float.IsFinite(body.Value) && body.Value is >=0 and <=1 ? Send($"volume {id} {body.Value.ToString(CultureInfo.InvariantCulture)}") : Task.FromResult(Results.BadRequest()));
app.MapPut("/api/channels/{id:int}/mute", (int id, Mute body) => id is >=1 and <=8 ? Send($"mute {id} {(body.Value ? 1 : 0)}") : Task.FromResult(Results.BadRequest()));
app.MapPut("/api/channels/{id:int}/solo", (int id, Solo body) => id is >=1 and <=8 && body.Value is bool value ? Send($"solo {id} {(value ? 1 : 0)}") : Task.FromResult(Results.BadRequest()));
app.Run();
record Gain(float Value);
record Volume(float Value);
record Mute(bool Value);
record Solo(bool? Value);
