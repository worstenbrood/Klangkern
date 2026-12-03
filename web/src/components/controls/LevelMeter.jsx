import React from 'react';
import { amplitudeToDecibels } from '../../audio/decibels.js';
import './mixer-controls.css';

const inputMeterFloor = -60;
const segmentCount = 15;
const horizontalThresholds = { warning: 0.84, critical: 0.96 };
const verticalThresholds = { warning: 11 / segmentCount, critical: 14 / segmentCount };
const segmentPositions = Array.from({ length: segmentCount }, (_, index) => index);

export function LevelMeter({ peak, label, accessibleLabel, horizontal = false }) {
  const level = Math.max(0, Math.min(1, peak ?? 0));
  const db = amplitudeToDecibels(peak);
  const litSegments = horizontal
    ? Math.max(0, Math.min(segmentCount, Math.round((db - inputMeterFloor) / -inputMeterFloor * segmentCount)))
    : Math.ceil(level * segmentCount);
  const reading = peak === undefined ? '—'
    : db < inputMeterFloor ? `<${inputMeterFloor} dBFS` : `${db.toFixed(1)} dBFS`;
  const { warning, critical } = horizontal ? horizontalThresholds : verticalThresholds;
  return (
    <span className={horizontal ? 'meter-row' : 'meter-column'}>
      <span className="level-meter">
        <meter aria-label={accessibleLabel} min="0" max="1" value={level}
          aria-valuetext={horizontal ? reading : undefined} />
        <span className="meter-segments" aria-hidden="true">
          {segmentPositions.map(position => {
            const index = horizontal ? position : segmentCount - 1 - position;
            const midpoint = (index + 0.5) / segmentCount;
            const state = midpoint >= critical ? 'critical' : midpoint >= warning ? 'warning' : 'normal';
            return <span key={position} data-state={index < litSegments ? state : undefined} />;
          })}
        </span>
      </span>
      <span aria-hidden="true">{horizontal ? reading : peak === undefined ? '—' : label}</span>
    </span>
  );
}
