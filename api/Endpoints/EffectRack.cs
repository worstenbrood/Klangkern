using Klangkern.Control;

namespace Klangkern.Api.Endpoints;

internal sealed record EffectRackSlot(int Kind, int Sources, bool Bypass, float[]? Parameters,
    float? Wet = null, int? RightSources = null);

internal sealed record EffectRack(uint Revision, EffectRackSlot[]? Slots, int[]? Routes)
{
    private const int SlotsPerRack = 8;
    private const int Disconnected = SlotsPerRack * 2 + 1;
    private const int LastSource = Disconnected + SlotsPerRack;
    private const int AllSources = ((1 << LastSource) - 1) & ~(1 << (Disconnected - 1));
    private const int MaximumParameters = 32;

    public bool IsValid() =>
        Slots is { Length: SlotsPerRack } && Routes is { Length: SlotsPerRack }
        && Slots.All(slot => slot is not null && slot.Kind >= 0
            && (slot.Sources & ~AllSources) == 0
            && (slot.RightSources is null || (slot.RightSources.Value & ~AllSources) == 0)
            && (slot.Wet is null or (>= 0f and <= 1f))
            && slot.Parameters is { Length: <= MaximumParameters } && slot.Parameters.All(float.IsFinite))
        && Routes.All(route => route is >= 0 and <= LastSource);

    public Rack ToWire()
    {
        var rack = new Rack { Revision = Revision };
        foreach (var slot in Slots!)
        {
            var entry = new RackSlot { Kind = (uint)slot.Kind, Sources = (uint)slot.Sources, Bypass = slot.Bypass };
            if (slot.Wet is { } wet) entry.Wet = wet;
            if (slot.RightSources is { } rightSources) entry.RightSources = (uint)rightSources;
            entry.Parameters.AddRange(slot.Parameters!);
            rack.Slots.Add(entry);
        }
        rack.Routes.AddRange(Routes!.Select(route => (uint)route));
        return rack;
    }
}
