import React from 'react';
import './mixer-controls.css';

export function GainKnob({ value, onChange, label = 'Gain', accessibleLabel = label, disabled = false }) {
  return (
    <div className="gain-control">
      <span>{label}</span>
      <span className="knob" style={{ '--angle': `${value * 135 - 135}deg` }}>
        <input aria-label={accessibleLabel} type="range" min="0" max="2" step="0.01"
          value={value} disabled={disabled} onChange={event => onChange(Number(event.target.value))} />
      </span>
      <output>{value.toFixed(2)}×</output>
    </div>
  );
}
