import React, { useRef, useState } from 'react';
import { amplitudeToDecibels, decibelsToAmplitude } from '../decibels.js';
import { LevelMeter } from './LevelMeter.jsx';
import { steppedValue, ValueEditor } from './ValueEditor.jsx';
import './mixer-controls.css';

const lowestFaderDecibels = -60;
const decibelStep = 0.1;
const volumeRange = { min: lowestFaderDecibels - decibelStep, max: 3, step: decibelStep, reset: 0 };
const faderScaleStyle = {
  '--fader-unity-offset': (volumeRange.max - volumeRange.reset) / (volumeRange.max - volumeRange.min),
};

function formatDecibels(decibels) {
  if (decibels === -Infinity) return '−∞ dB';
  const reading = decibels.toFixed(1);
  return `${Number(reading) > 0 ? '+' : ''}${reading} dB`;
}

export function VolumeFader({
  value, onChange, label = 'Volume', accessibleLabel = label,
  disabled = false, peak, meterLabel = 'Output level',
}) {
  const [editorOpen, setEditorOpen] = useState(false);
  const range = useRef(null);
  const pointer = useRef('');
  const gesture = useRef(null);
  const { min, max, step } = volumeRange;
  const decibels = amplitudeToDecibels(value);
  const faderValue = decibels === -Infinity ? min : Math.min(max, Math.max(lowestFaderDecibels, decibels));
  const displayValue = formatDecibels(decibels);

  function changeDecibels(next) {
    onChange(decibelsToAmplitude(next === min ? -Infinity : next));
  }

  function drag(y) {
    const active = gesture.current;
    const fraction = (active.bottom - y) / active.travel;
    const next = steppedValue(min + fraction * (max - min), min, max, step);
    if (next === active.lastValue) return;
    active.lastValue = next;
    changeDecibels(next);
  }

  function startDrag(event) {
    if (disabled || !event.isPrimary || event.button !== 0) return;
    pointer.current = event.pointerType;
    if (event.pointerType !== 'mouse') return;
    event.preventDefault();
    const track = event.currentTarget;
    const bounds = track.getBoundingClientRect();
    const thumb = parseFloat(window.getComputedStyle(track).getPropertyValue('--fader-thumb-height'));
    gesture.current = { bottom: bounds.bottom - thumb / 2, travel: Math.max(1, bounds.height - thumb),
      lastValue: steppedValue(faderValue, min, max, step) };
    track.setPointerCapture(event.pointerId);
    range.current.focus({ preventScroll: true });
    drag(event.clientY);
  }

  return (
    <div className="volume-control">
      <span>{label}</span>
      <span className="fader" style={faderScaleStyle}>
        {peak !== undefined && <LevelMeter peak={peak} label="OUT" accessibleLabel={meterLabel} />}
        <span className="fader-track" onPointerDown={startDrag}
          onPointerMove={event => {
            if (!disabled && gesture.current && event.currentTarget.hasPointerCapture(event.pointerId))
              drag(event.clientY);
          }}
          onLostPointerCapture={() => { gesture.current = null; }}
          onClick={() => { if (!disabled && pointer.current !== 'mouse') setEditorOpen(true); }}>
          <input ref={range} aria-label={accessibleLabel} aria-valuetext={displayValue} aria-orientation="vertical"
            type="range" min={min} max={max} step={step} value={faderValue}
            disabled={disabled} onChange={event => changeDecibels(event.target.valueAsNumber)}
            onKeyDown={event => {
              if (event.key === 'Enter') {
                event.preventDefault();
                setEditorOpen(true);
              }
            }} />
        </span>
        <span className="fader-scale" aria-hidden="true"><span className="fader-unity-mark">0 dB</span></span>
      </span>
      <output>{displayValue}</output>
      {editorOpen && <ValueEditor {...volumeRange} label={accessibleLabel} value={faderValue}
        formatValue={next => next === faderValue ? displayValue : formatDecibels(next === min ? -Infinity : next)}
        disabled={disabled} apply={changeDecibels} close={() => setEditorOpen(false)} />}
    </div>
  );
}
