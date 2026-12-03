import { defaultEffectHue } from '../patchbay/patchbayColors.js';

const minimumStackedEffectControls = 4;
export const stacksEffectControls = (slot, plugin) =>
  (plugin?.parameters.length ?? 0) + Number(slot.wet != null) >= minimumStackedEffectControls;

const legacyMaskWidth = 31;
const legacyRackCapacity = 8;
export const disconnectedRoute = rack => rack.routes.length + legacyRackCapacity + 1;
export const leftSource = (rack, index) => index < legacyRackCapacity
  ? rack.routes.length + index + 1
  : disconnectedRoute(rack) + legacyRackCapacity + 2 * (index - legacyRackCapacity) + 1;
export const rightSource = (rack, index) => index < legacyRackCapacity
  ? disconnectedRoute(rack) + index + 1
  : leftSource(rack, index) + 1;
export const isStereoInput = plugin => plugin?.format === 'vst3' && plugin.inputs?.[0]?.channels === 2;

function sourceIds(mask, extended = []) {
  const ids = [];
  for (let bits = mask; bits; bits &= bits - 1) {
    ids.push(32 - Math.clz32(bits & -bits));
  }
  return ids.concat(extended);
}

export function effectSources(slot, right = false) {
  return right && slot.rightSources != null
    ? sourceIds(slot.rightSources, slot.extendedRightSources)
    : sourceIds(slot.sources, slot.extendedSources);
}

export function writeEffectSources(slot, sources, right = false) {
  let mask = 0;
  const extended = [];
  for (const source of sources) {
    if (source <= legacyMaskWidth) mask |= 1 << (source - 1);
    else extended.push(source);
  }
  return right ? { ...slot, rightSources: mask, extendedRightSources: extended }
    : { ...slot, sources: mask, extendedSources: extended };
}

function effectInputPorts(index, slot, plugin) {
  const name = plugin?.inputs?.[0]?.name || 'IN';
  const stereo = isStereoInput(plugin) || (!plugin && slot.rightSources != null);
  const left = { port: `e${index + 1}`, name: stereo ? `${name} L` : name, right: false, sources: effectSources(slot) };
  return stereo
    ? [left, { port: `r${index + 1}`, name: `${name} R`, right: true, sources: effectSources(slot, true) }]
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
  const remapSources = sources => sources.map(source => outputRemap.get(source) ?? source);
  const slots = rack.slots.map((_, position) => {
    const index = positions.indexOf(position);
    const previous = index < 0 ? position : order[index];
    const slot = rack.slots[previous];
    if (!slot.kind) return slot;
    const remapped = {
      ...writeEffectSources(slot, remapSources(effectSources(slot))),
      colorHue: index < 0 ? slot.colorHue : slot.colorHue ?? defaultEffectHue(previous, slot.kind),
    };
    return slot.rightSources == null ? remapped
      : writeEffectSources(remapped, remapSources(effectSources(slot, true)), true);
  });
  return { ...rack, slots, routes: rack.routes.map(source => outputRemap.get(source) ?? source) };
}
