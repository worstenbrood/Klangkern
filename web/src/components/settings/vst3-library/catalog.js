export function libraryRows(bundles, plugins, bundleKinds) {
  const activeKinds = new Set();
  for (const plugin of plugins ?? []) {
    if (plugin.format === 'vst3') activeKinds.add(plugin.kind);
  }
  return bundles.map(bundle => ({
    ...bundle,
    active: bundleKinds ? bundleKinds[bundle.id]?.some(kind => activeKinds.has(kind)) ?? false : null,
  }));
}
