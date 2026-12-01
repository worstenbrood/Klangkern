export const sourceBit = source => 1 << (source - 1);
export const disconnectedRoute = rack => rack.routes.length + rack.slots.length + 1;
export const leftSource = (rack, index) => rack.routes.length + index + 1;
export const rightSource = (rack, index) => disconnectedRoute(rack) + index + 1;
export const isStereoInput = plugin => plugin?.format === 'vst3' && plugin.inputs?.[0]?.channels === 2;

function effectInputPorts(index, slot, plugin) {
  const name = plugin?.inputs?.[0]?.name || 'IN';
  const stereo = isStereoInput(plugin) || (!plugin && slot.rightSources != null);
  const left = { port: `e${index + 1}`, name: stereo ? `${name} L` : name, field: 'sources', sources: slot.sources };
  return stereo
    ? [left, { port: `r${index + 1}`, name: `${name} R`, field: 'rightSources',
        sources: slot.rightSources ?? slot.sources }]
    : [left];
}

export function effectOutputPorts(rack, index, plugin) {
  const bus = plugin?.outputs?.[0];
  const name = bus?.name || 'OUT';
  const source = leftSource(rack, index);
  return plugin?.format === 'vst3' && bus?.channels === 2
    ? [{ source, name: `${name} L` }, { source: rightSource(rack, index), name: `${name} R` }]
    : [{ source, name }];
}

export function populatedSlots(rack, plugins) {
  const definitions = new Map(plugins.map(plugin => [plugin.kind, plugin]));
  return rack.slots.flatMap((slot, index) => {
    if (!slot.kind) return [];
    const plugin = definitions.get(slot.kind);
    return [{
      slot, index, plugin,
      inputPorts: effectInputPorts(index, slot, plugin),
      outputPorts: effectOutputPorts(rack, index, plugin),
    }];
  });
}

export function replaceSlot(rack, index, value) {
  return { ...rack, slots: rack.slots.map((slot, i) => i === index ? value : slot) };
}
