import { lazy, useEffect, useState } from 'react';

export const tabs = [
  { label: 'Mixer', path: '/mixer', patch: '/mixer/patchbay', backLabel: 'Back to mixer' },
  { label: 'Effects', path: '/effects', patch: '/effects/patchbay', backLabel: 'Back to effects rack' },
  { label: 'Presets', path: '/presets' },
  { label: 'Status', path: '/status' },
  { label: 'Settings', path: '/settings' },
];

const views = new Map([
  ['/mixer', lazy(() => import('../views/MixerView.jsx'))],
  ['/mixer/patchbay', lazy(() => import('../views/MixerPatchbay.jsx'))],
  ['/effects', lazy(() => import('../views/EffectsView.jsx'))],
  ['/effects/patchbay', lazy(() => import('../views/EffectsPatchbayView.jsx'))],
  ['/presets', lazy(() => import('../components/presets/Presets.jsx').then(module => ({ default: module.Presets })))],
  ['/status', lazy(() => import('../views/StatusView.jsx'))],
  ['/settings', lazy(() => import('../components/settings/AudioSettings.jsx').then(module => ({ default: module.AudioSettings })))],
]);

function currentPath() {
  return window.location.pathname.replace(/\/+$/, '').toLowerCase() || tabs[0].path;
}

export function useNavigation() {
  const [path, setPath] = useState(currentPath);

  useEffect(() => {
    const update = () => setPath(currentPath());
    window.addEventListener('popstate', update);
    return () => window.removeEventListener('popstate', update);
  }, []);

  function navigate(next) {
    if (path === next) return;
    window.history.pushState(null, '', next);
    setPath(next);
    window.scrollTo(0, 0);
  }

  function followLink(event, next) {
    if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
    event.preventDefault();
    navigate(next);
  }

  const tab = tabs.find(entry => entry.path === path || entry.patch === path);
  return { path, tab, View: views.get(path), navigate, followLink };
}
