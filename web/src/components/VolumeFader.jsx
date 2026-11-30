import React from 'react';
import './mixer-controls.css';

export function VolumeFader({
  value, onChange, label = 'Volume', accessibleLabel = label,
  disabled = false, peak, meterLabel = 'Output level',
}) {
  const level = Math.max(0, Math.min(1, peak ?? 0));
  return (
    <div className="volume-control">
      <span>{label}</span>
      <span className="fader">
        {peak !== undefined && (
          <span className="level-meter" style={{ '--level': `${Math.round(level * 15) / 15 * 100}%` }}>
            <meter aria-label={meterLabel} min="0" max="1" value={level} />
          </span>
        )}
        <input aria-label={accessibleLabel} type="range" min="0" max="1" step="0.01"
          value={value} disabled={disabled} onChange={event => onChange(Number(event.target.value))} />
      </span>
      <output>{Math.round(value * 100)}%</output>
    </div>
  );
}
