import { defaultEffectHue } from '../patchbay/patchbayColors.js';

const minimumStackedEffectControls = 4;
export const stacksEffectControls = (slot, plugin) =>
  (plugin?.parameters.length ?? 0) + Number(slot.wet != null) >= minimumStackedEffectControls;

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

export function populatedSlots(rack, plugins, hiddenEffectKinds = []) {
  const definitions = new Map(plugins.map(plugin => [plugin.kind, plugin]));
  return rack.slots.flatMap((slot, index) => {
    if (!slot.kind || hiddenEffectKinds.includes(slot.kind)) return [];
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

export function moveEffect(rack, from, to, positions = rack.slots.flatMap((slot, index) => slot.kind ? [index] : [])) {
  const order = [...positions];
  const start = order.indexOf(from);
  const end = order.indexOf(to);
  if (start < 0 || end < 0 || start === end) return rack;
  order.splice(start, 1);
  order.splice(end, 0, from);

  const outputRemap = new Map(positions.flatMap((position, index) => [
    [leftSource(rack, order[index]), leftSource(rack, position)],
    [rightSource(rack, order[index]), rightSource(rack, position)],
  ]));
  const remapSources = sources => {
    let remapped = sources;
    for (const [source] of outputRemap) remapped &= ~sourceBit(source);
    for (const [source, target] of outputRemap) {
      if (sources & sourceBit(source)) remapped |= sourceBit(target);
    }
    return remapped;
  };
  const slots = rack.slots.map((_, position) => {
    const index = positions.indexOf(position);
    const previous = index < 0 ? position : order[index];
    const slot = rack.slots[previous];
    if (!slot.kind) return slot;
    return {
      ...slot,
      colorHue: index < 0 ? slot.colorHue : slot.colorHue ?? defaultEffectHue(previous, slot.kind),
      sources: remapSources(slot.sources),
      rightSources: slot.rightSources == null ? slot.rightSources : remapSources(slot.rightSources),
    };
  });
  return { ...rack, slots, routes: rack.routes.map(source => outputRemap.get(source) ?? source) };
}
