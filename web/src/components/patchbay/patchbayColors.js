const inputColors = ['#e9a365', '#7ecfb1', '#79adea', '#e48091', '#d2bd6d', '#a8a0ed', '#77c5d0', '#db92d0'];

export const inputColor = channel => inputColors[channel - 1];

// Separate hue bands keep adjacent and duplicate effects distinguishable.
const effectHues = [263, 53, 192, 328, 112, 19, 220, 157, 288, 78, 238];
const effectHueVariation = 6;
const effectColorSeed = 0x9e3779b1;

export function defaultEffectHue(slotIndex, kind) {
  const base = effectHues[slotIndex % effectHues.length];
  const seed = Math.imul(kind ^ (slotIndex + 1), effectColorSeed) >>> 0;
  const variation = seed % (2 * effectHueVariation + 1) - effectHueVariation;
  return base + variation;
}

export function effectColor(slotIndex, slot) {
  const hue = slot.colorHue ?? defaultEffectHue(slotIndex, slot.kind);
  return `hsl(${hue} 72% 68%)`;
}
