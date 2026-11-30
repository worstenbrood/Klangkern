import React from 'react';
import './mixer-controls.css';

export function LevelMeter({ peak, label, accessibleLabel }) {
  const level = Math.max(0, Math.min(1, peak ?? 0));
  return (
    <span className="meter-column">
      <span className="level-meter" style={{ '--level': `${Math.ceil(level * 15) / 15 * 100}%` }}>
        <meter aria-label={accessibleLabel} min="0" max="1" value={level} />
      </span>
      <span aria-hidden="true">{peak === undefined ? '—' : label}</span>
    </span>
  );
}
