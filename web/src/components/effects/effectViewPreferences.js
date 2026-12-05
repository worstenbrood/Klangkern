const storagePrefix = 'klangkern.effectNativeViews.';

export function effectViewKeys(slots) {
  const occurrences = new Map();
  return slots.map(slot => {
    if (!slot.kind) return null;
    const identity = `${slot.kind}:${slot.colorHue ?? ''}`;
    const occurrence = occurrences.get(identity) ?? 0;
    occurrences.set(identity, occurrence + 1);
    return `${identity}:${occurrence}`;
  });
}

export function readEffectViews(deviceProfile) {
  try {
    const stored = JSON.parse(localStorage.getItem(storagePrefix + (deviceProfile ?? 'default')));
    if (Array.isArray(stored)) return new Set(stored.filter(key => typeof key === 'string'));
  } catch {}
  return new Set();
}

export function storeEffectViews(deviceProfile, views) {
  try {
    localStorage.setItem(storagePrefix + (deviceProfile ?? 'default'), JSON.stringify([...views]));
  } catch {}
}
