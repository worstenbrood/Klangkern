import { useCallback, useEffect, useRef } from 'react';

const editInterval = 90;

export function useRackEdits(rack, busy, save) {
  const current = useRef({ rack, busy, save });
  current.current = { rack, busy, save };
  const pending = useRef(new Map());
  const timer = useRef(null);
  const saving = useRef(false);
  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      clearTimeout(timer.current);
    };
  }, []);

  const schedule = useCallback(function schedule(delay = editInterval) {
    if (timer.current !== null || saving.current || !mounted.current) return;
    timer.current = setTimeout(async () => {
      timer.current = null;
      const { rack, busy, save } = current.current;
      if (busy) { schedule(); return; }
      const edits = pending.current;
      pending.current = new Map();
      const slots = rack.slots.map((slot, index) => {
        const batch = edits.get(index);
        if (!batch || slot.kind !== batch.kind || slot.colorHue !== batch.colorHue) return slot;
        const bypass = batch.bypass ?? slot.bypass;
        const parameters = batch.values.size
          ? slot.parameters.map((value, parameter) => batch.values.get(parameter) ?? value)
          : slot.parameters;
        return bypass !== slot.bypass || parameters.some((value, parameter) => value !== slot.parameters[parameter])
          ? { ...slot, bypass, parameters } : slot;
      });
      if (!slots.some((slot, index) => slot !== rack.slots[index])) return;
      saving.current = true;
      try {
        const saved = await save({ ...rack, slots }, { background: true });
        if (saved && current.current.rack.revision === rack.revision) {
          current.current = { ...current.current, rack: saved };
        }
      } finally {
        saving.current = false;
        if (pending.current.size) schedule();
      }
    }, delay);
  }, []);

  return useCallback((index, slot, { parameter, value, bypass }) => {
    let batch = pending.current.get(index);
    if (!batch || batch.kind !== slot.kind || batch.colorHue !== slot.colorHue) {
      batch = { kind: slot.kind, colorHue: slot.colorHue, values: new Map() };
      pending.current.set(index, batch);
    }
    if (bypass === undefined) {
      batch.values.set(parameter, value);
      schedule();
    } else {
      batch.bypass = bypass;
      schedule(0);
    }
  }, [schedule]);
}
