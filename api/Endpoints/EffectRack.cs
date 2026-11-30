using System.Globalization;

namespace Klangkern.Api.Endpoints;

internal sealed record EffectRackSlot(int Kind, int Source, bool Bypass, float Parameter);

internal sealed record EffectRack(uint Revision, EffectRackSlot[]? Slots, int[]? Routes)
{
    private const int SlotsPerRack = 8;
    private const int Disconnected = SlotsPerRack * 2 + 1;

    public bool IsValid() =>
        Slots is { Length: SlotsPerRack } && Routes is { Length: SlotsPerRack }
        && Slots.All(slot => slot is not null && slot.Kind is >= 0 and <= 2
            && slot.Source is >= 0 and < Disconnected && slot.Parameter is >= 0 and <= 10)
        && Routes.All(route => route is >= 0 and <= Disconnected);

    public string Command(uint revision)
    {
        var slots = Slots!.Select(slot => FormattableString.Invariant(
            $"{slot.Kind} {slot.Source} {(slot.Bypass ? 1 : 0)} {slot.Parameter:R}"));
        return $"rack {revision.ToString(CultureInfo.InvariantCulture)} {string.Join(" ", slots)} {string.Join(" ", Routes!)}";
    }
}
