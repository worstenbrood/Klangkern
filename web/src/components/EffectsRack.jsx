import React, { useState } from 'react';
import { RotaryKnob } from './GainKnob.jsx';
import { EffectEnabled } from './EffectEnabled.jsx';
import './effect-rack.css';

const driveSensitivity = { normal: 0.05, fine: 0.01 };
const defaultDrive = 3;

export function LegacyOutputEffects({ outputs, change }) {
  const [open, setOpen] = useState(false);
  const configured = outputs.some(({ effect, effectDrive }) => effect === 1
    || (effectDrive != null && effectDrive !== defaultDrive));
  if (!configured && !open) return null;

  return (
    <details open={open} onToggle={event => setOpen(event.currentTarget.open)}>
      <summary>Mixer output effects</summary>
      <EffectsRack outputs={outputs} change={change} />
    </details>
  );
}

export function EffectsRack({ outputs, change }) {
  return (
    <section className="effects-rack" aria-label="Effects rack">
      {outputs.map(({ id, source, effect, effectDrive }) => (
        <article className="effect-unit" data-effect-enabled={effect === 1} key={id}>
          <header>
            <h2>Saturation</h2>
            <span>{source ? `IN ${source} → OUT ${id}` : `OUT ${id} · No input`}</span>
          </header>
          <RotaryKnob label="Drive" accessibleLabel={`Saturation Drive output ${id}`}
            value={effectDrive ?? defaultDrive} min={0} max={10} step={0.1} reset={defaultDrive}
            formatValue={value => value.toFixed(1)} dragSensitivity={driveSensitivity}
            resetHint="Drag up or down. Hold Shift for finer adjustment. Double-click to reset Drive."
            disabled={effectDrive === undefined} onChange={value => change(id, 'effectDrive', value)} />
          <EffectEnabled label={`Enable effect on output ${id}`} checked={effect === 1}
            disabled={effect === undefined} onChange={checked => change(id, 'effect', checked ? 1 : 0)} />
        </article>
      ))}
    </section>
  );
}
