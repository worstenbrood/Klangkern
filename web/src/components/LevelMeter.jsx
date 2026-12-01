import React from 'react';
import { amplitudeToDecibels } from '../decibels.js';
import './mixer-controls.css';

const inputMeterFloor = -60;

export function LevelMeter({ peak, label, accessibleLabel, horizontal = false }) {
  const level = Math.max(0, Math.min(1, peak ?? 0));
  const db = amplitudeToDecibels(peak);
  const meterFill = horizontal
    ? Math.max(0, Math.min(100, 100 * (db - inputMeterFloor) / -inputMeterFloor))
    : Math.ceil(level * 15) / 15 * 100;
  const reading = peak === undefined ? '—'
    : db < inputMeterFloor ? `<${inputMeterFloor} dBFS` : `${db.toFixed(1)} dBFS`;
  return (
    <span className={horizontal ? 'meter-row' : 'meter-column'}>
      <span className="level-meter" style={{ '--level': `${meterFill}%` }}>
        <meter aria-label={accessibleLabel} min="0" max="1" value={level}
          aria-valuetext={horizontal ? reading : undefined} />
      </span>
      <span aria-hidden="true">{horizontal ? reading : peak === undefined ? '—' : label}</span>
    </span>
  );
}
