export function populatedSlots(rack, plugins) {
  const definitions = new Map(plugins.map(plugin => [plugin.kind, plugin]));
  return rack.slots.flatMap((slot, index) => {
    if (!slot.kind) return [];
    const plugin = definitions.get(slot.kind);
    return [{
      slot, index, plugin,
      inputName: plugin?.inputs?.[0]?.name || 'IN',
      outputName: plugin?.outputs?.[0]?.name || 'OUT',
    }];
  });
}

export function replaceSlot(rack, index, value) {
  return { ...rack, slots: rack.slots.map((slot, i) => i === index ? value : slot) };
}
