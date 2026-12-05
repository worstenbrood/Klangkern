const windowsSuffix = ' (Windows)';
const empty = [];

export function libraryRows(bundles, plugins = empty, bundleKinds = {}) {
  const active = new Map(plugins.filter(plugin => plugin.format === 'vst3')
    .map(plugin => [plugin.kind, plugin]));
  const matched = new Set();
  const className = plugin => plugin.name.endsWith(windowsSuffix)
    ? plugin.name.slice(0, -windowsSuffix.length)
    : plugin.name;

  const rows = bundles.map(bundle => {
    const classes = [];
    for (const kind of bundleKinds[bundle.id] ?? empty) {
      const plugin = active.get(kind);
      if (!plugin) continue;
      matched.add(kind);
      classes.push(className(plugin));
    }
    return { ...bundle, classes, installed: true };
  });
  for (const [kind, plugin] of active) {
    if (matched.has(kind)) continue;
    rows.push({
      id: `class-${kind}`,
      windows: plugin.name.endsWith(windowsSuffix),
      classes: [className(plugin)],
      installed: false,
    });
  }
  return rows;
}
