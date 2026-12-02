import React, { useEffect, useState } from 'react';
import { RotaryKnob } from '../controls/GainKnob.jsx';
import { RackIconButton } from './RackIconButton.jsx';

const bypassIcon = 'M12 3v9m-5.3-7a8 8 0 1 0 10.6 0';

export function PluginParameter({ accessibleLabel, parameter, value, disabled, update }) {
  const [draft, setDraft] = useState(value);
  useEffect(() => { if (!disabled) setDraft(value); }, [value, disabled]);
  const { name, min, max, step, unit, type } = parameter;
  const label = accessibleLabel ?? name;
  if (parameter.hostBypass) return (
    <RackIconButton label={label} path={bypassIcon} disabled={disabled}
      aria-pressed={value === max} onClick={() => update(value === max ? min : max)} />
  );
  if (type === 'boolean') return (
    <button type="button" className="mixer-button" disabled={disabled}
      aria-pressed={value === max} aria-label={label} onClick={() => update(value === max ? min : max)}>
      {name}
    </button>
  );
  const scale = unit.trim() === '%' && min === 0 && max === 1 ? 100 : 1;
  const displayStep = Number((step * scale).toFixed(3));
  const decimals = String(displayStep).split('.')[1]?.length ?? 0;
  const range = max - min;
  return <RotaryKnob value={draft} disabled={disabled} onChange={setDraft}
    onCommit={next => { if (next !== value) update(next); }}
    label={name} accessibleLabel={label} min={min} max={max} step={step} reset={parameter.default}
    dragSensitivity={{ normal: range / 250, fine: range / 1250 }}
    formatValue={next => `${(next * scale).toFixed(decimals)}${unit}`}
    resetHint={`Drag up or down. Hold Shift for finer adjustment. Double-click to reset ${name}.`} />;
}
