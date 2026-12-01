import React from 'react';
import { amplitudeToDecibels } from '../decibels.js';
import './mixer-controls.css';

const inputMeterFloor = -60;
const segmentCount = 15;
const horizontalSegments = Array.from({ length: segmentCount }, (_, index) => {
  const midpoint = (index + 0.5) / segmentCount;
  return midpoint >= 0.96 ? 'critical' : midpoint >= 0.84 ? 'warning' : 'normal';
});

export function LevelMeter({ peak, label, accessibleLabel, horizontal = false }) {
  const level = Math.max(0, Math.min(1, peak ?? 0));
  const db = amplitudeToDecibels(peak);
  const meterFill = horizontal
    ? Math.max(0, Math.min(100, 100 * (db - inputMeterFloor) / -inputMeterFloor))
    : Math.ceil(level * segmentCount) / segmentCount * 100;
  const reading = peak === undefined ? '—'
    : db < inputMeterFloor ? `<${inputMeterFloor} dBFS` : `${db.toFixed(1)} dBFS`;
  return (
    <span className={horizontal ? 'meter-row' : 'meter-column'}>
      <span className="level-meter" style={{ '--level': `${meterFill}%` }}>
        <meter aria-label={accessibleLabel} min="0" max="1" value={level}
          aria-valuetext={horizontal ? reading : undefined} />
        {horizontal && <span className="meter-segments" aria-hidden="true">
          {horizontalSegments.map((state, index) => {
            const fill = Math.max(0, Math.min(1, meterFill * segmentCount / 100 - index));
            return <span key={index} data-state={state} style={{ '--segment-fill': `${fill * 100}%` }} />;
          })}
        </span>}
      </span>
      <span aria-hidden="true">{horizontal ? reading : peak === undefined ? '—' : label}</span>
    </span>
  );
}
