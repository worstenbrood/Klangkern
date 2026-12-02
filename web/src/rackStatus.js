function applyIndexedChanges(values, changes) {
  const updated = [...values];
  for (const [index, value] of changes) updated[index] = value;
  return updated;
}

export function applyRackDelta(rack, delta) {
  const slots = delta.slots ? [...rack.slots] : rack.slots;
  for (const { index, fields, parameterChanges } of delta.slots ?? []) {
    const updated = { ...slots[index], ...fields };
    if (parameterChanges) {
      updated.parameters = applyIndexedChanges(updated.parameters, parameterChanges);
    }
    slots[index] = updated;
  }
  const routes = delta.routeChanges ? applyIndexedChanges(rack.routes, delta.routeChanges) : rack.routes;
  return { ...rack, revision: delta.revision, slots, routes };
}
