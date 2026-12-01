using Klangkern.Control;

namespace Klangkern.Api.Endpoints;

internal sealed record EffectRackSlot(int Kind, int Sources, bool Bypass, float[]? Parameters, float? Wet = null);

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
            && (slot.Wet is null or (>= 0f and <= 1f))
            && slot.Parameters is { Length: <= MaximumParameters } && slot.Parameters.All(float.IsFinite))
        && Routes.All(route => route is >= 0 and <= Disconnected);

    public Rack ToWire()
    {
        var rack = new Rack { Revision = Revision };
        foreach (var slot in Slots!)
        {
            var entry = new RackSlot { Kind = (uint)slot.Kind, Sources = (uint)slot.Sources, Bypass = slot.Bypass };
            if (slot.Wet is { } wet) entry.Wet = wet;
            entry.Parameters.AddRange(slot.Parameters!);
            rack.Slots.Add(entry);
        }
        rack.Routes.AddRange(Routes!.Select(route => (uint)route));
        return rack;
    }
}
