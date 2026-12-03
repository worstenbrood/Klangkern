const storageKey = 'klangkern.vstView';
export const rateOptions = [5, 10, 15, 20, 24, 30, 45, 60];
export const scaleOptions = [50, 75, 100];
export const defaultVstViewSettings = {
  frameRate: 30,
  pointerRate: 30,
  scale: 100,
  interactive: true,
  wheel: true,
};

export function readVstViewSettings() {
  let saved;
  try { saved = JSON.parse(localStorage.getItem(storageKey)); }
  catch { return defaultVstViewSettings; }
  if (!saved) return defaultVstViewSettings;
  const choice = (choices, key) => choices.includes(saved[key]) ? saved[key] : defaultVstViewSettings[key];
  const flag = key => typeof saved[key] === 'boolean' ? saved[key] : defaultVstViewSettings[key];
  return {
    frameRate: choice(rateOptions, 'frameRate'),
    pointerRate: choice(rateOptions, 'pointerRate'),
    scale: choice(scaleOptions, 'scale'),
    interactive: flag('interactive'),
    wheel: flag('wheel'),
  };
}

export function storeVstViewSettings(settings) {
  try {
    localStorage.setItem(storageKey, JSON.stringify(settings));
    return true;
  } catch {
    return false;
  }
}
