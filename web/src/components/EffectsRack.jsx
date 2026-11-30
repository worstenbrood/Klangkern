import React from 'react';
import { RotaryKnob } from './GainKnob.jsx';

const driveSensitivity = { normal: 0.05, fine: 0.01 };
const defaultDrive = 3;

export function EffectsRack({ outputs, change }) {
  return (
    <section className="effects-rack" aria-label="Effects rack">
      {outputs.map(({ id, source, effect, effectDrive }) => (
        <article className="effect-unit" key={id}>
          <header>
            <h2>Saturation</h2>
            <span>{source ? `IN ${source} → OUT ${id}` : `OUT ${id} · No input`}</span>
          </header>
          <RotaryKnob label="Drive" accessibleLabel={`Saturation Drive output ${id}`}
            value={effectDrive ?? defaultDrive} min={0} max={10} step={0.1} reset={defaultDrive}
            displayValue={(effectDrive ?? defaultDrive).toFixed(1)} dragSensitivity={driveSensitivity}
            resetHint="Drag up or down. Hold Shift for finer adjustment. Double-click to reset Drive."
            disabled={effectDrive === undefined} onChange={value => change(id, 'effectDrive', value)} />
          <button type="button" className="mixer-button effect-bypass" aria-label={`Bypass effect on output ${id}`}
            aria-pressed={effect === 0} disabled={effect === undefined}
            onClick={() => change(id, 'effect', effect === 1 ? 0 : 1)}>
            {effect === 1 ? 'Active' : 'Bypass'}
          </button>
        </article>
      ))}
    </section>
  );
}
