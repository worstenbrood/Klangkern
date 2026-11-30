import React from 'react';
import { LevelMeter } from './LevelMeter.jsx';
import './mixer-controls.css';

export function VolumeFader({
  value, onChange, label = 'Volume', accessibleLabel = label,
  disabled = false, peak, meterLabel = 'Output level',
}) {
  return (
    <div className="volume-control">
      <span>{label}</span>
      <span className="fader">
        {peak !== undefined && <LevelMeter peak={peak} label="OUT" accessibleLabel={meterLabel} />}
        <input aria-label={accessibleLabel} type="range" min="0" max="1" step="0.01"
          value={value} disabled={disabled} onChange={event => onChange(Number(event.target.value))} />
      </span>
      <output>{Math.round(value * 100)}%</output>
    </div>
  );
}
