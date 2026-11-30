using System.Globalization;

namespace Klangkern.Api.Endpoints;

internal sealed record EffectRackSlot(int Kind, int Sources, bool Bypass, float[]? Parameters);

internal sealed record EffectRack(uint Revision, EffectRackSlot[]? Slots, int[]? Routes)
{
    private const int SlotsPerRack = 8;
    private const int Disconnected = SlotsPerRack * 2 + 1;
    private const int AllSources = (1 << (SlotsPerRack * 2)) - 1;
    private const int MaximumParameters = 32;

    public bool IsValid() =>
        Slots is { Length: SlotsPerRack } && Routes is { Length: SlotsPerRack }
        && Slots.All(slot => slot is not null && slot.Kind >= 0
            && slot.Sources is >= 0 and <= AllSources
            && slot.Parameters is { Length: <= MaximumParameters } && slot.Parameters.All(float.IsFinite))
        && Routes.All(route => route is >= 0 and <= Disconnected);

    public string Command(uint revision)
    {
        var slots = Slots!.Select(slot =>
        {
            var parameters = slot.Parameters!;
            var values = string.Join(" ", parameters.Select(value => value.ToString("R", CultureInfo.InvariantCulture)));
            return FormattableString.Invariant($"{slot.Kind} {slot.Sources} {(slot.Bypass ? 1 : 0)} {parameters.Length} {values}");
        });
        return $"rackPlugins {revision.ToString(CultureInfo.InvariantCulture)} {string.Join(" ", slots)} {string.Join(" ", Routes!)}";
    }
}
