import React, { useEffect, useRef, useState } from 'react';
import { amplitudeToDecibels, decibelsToAmplitude } from '../../audio/decibels.js';
import { LevelMeter } from './LevelMeter.jsx';
import { steppedValue, ValueEditor } from './ValueEditor.jsx';
import './mixer-controls.css';

const lowestFaderDecibels = -60;
const decibelStep = 0.1;
const doubleClickWindow = 300;
const dragThreshold = 6;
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
  disabled = false, meters,
}) {
  const [editorOpen, setEditorOpen] = useState(false);
  const range = useRef(null);
  const pointer = useRef('');
  const gesture = useRef(null);
  const dragged = useRef(false);
  const pendingClick = useRef(null);
  const { min, max, step } = volumeRange;
  const decibels = amplitudeToDecibels(value);
  const faderValue = decibels === -Infinity ? min : Math.min(max, Math.max(lowestFaderDecibels, decibels));
  const displayValue = formatDecibels(decibels);

  useEffect(() => () => clearTimeout(pendingClick.current), []);

  function changeDecibels(next) {
    onChange(decibelsToAmplitude(next === min ? -Infinity : next));
  }

  function valueAt(track, y) {
    const bounds = track.getBoundingClientRect();
    const thumb = parseFloat(window.getComputedStyle(track).getPropertyValue('--fader-thumb-height'));
    const bottom = bounds.bottom - thumb / 2;
    const travel = Math.max(1, bounds.height - thumb);
    return steppedValue(min + (bottom - y) / travel * (max - min), min, max, step);
  }

  function cancelClick() {
    clearTimeout(pendingClick.current);
    pendingClick.current = null;
  }

  function reset() {
    cancelClick();
    if (!disabled && faderValue !== volumeRange.reset) changeDecibels(volumeRange.reset);
  }

  function startDrag(event) {
    if (disabled || !event.isPrimary || event.button !== 0) return;
    pointer.current = event.pointerType;
    dragged.current = false;
    if (event.pointerType !== 'mouse') return;
    event.preventDefault();
    gesture.current = {
      x: event.clientX, y: event.clientY,
      lastValue: steppedValue(faderValue, min, max, step),
    };
    event.currentTarget.setPointerCapture(event.pointerId);
    range.current.focus({ preventScroll: true });
  }

  function moveDrag(event) {
    const track = event.currentTarget;
    const active = gesture.current;
    if (!active || disabled || !track.hasPointerCapture(event.pointerId)) return;
    if (!dragged.current) {
      if (Math.hypot(event.clientX - active.x, event.clientY - active.y) < dragThreshold) return;
      dragged.current = true;
      cancelClick();
    }
    const next = valueAt(track, event.clientY);
    if (next === active.lastValue) return;
    active.lastValue = next;
    changeDecibels(next);
  }

  function click(event) {
    if (disabled) return;
    if (event.detail === 0) {
      setEditorOpen(true);
      return;
    }
    if (dragged.current) return;
    const mouse = pointer.current === 'mouse';
    if (pendingClick.current !== null || (mouse && event.detail > 1)) {
      reset();
      return;
    }
    const next = mouse ? valueAt(event.currentTarget, event.clientY) : null;
    // Wait for a possible double click before changing the audio level.
    pendingClick.current = setTimeout(() => {
      pendingClick.current = null;
      if (!range.current || range.current.disabled) return;
      if (mouse) changeDecibels(next);
      else setEditorOpen(true);
    }, doubleClickWindow);
  }

  return (
    <div className="volume-control">
      <span>{label}</span>
      <span className="fader" style={faderScaleStyle}>
        {meters.filter(({ peak }) => peak !== undefined || meters.length > 1).map(({ id, peak, label }) => (
          <LevelMeter key={id} peak={peak} label={label} accessibleLabel={`Output level channel ${id}`} />
        ))}
        <span className="fader-track" title="Drag to adjust. Double-click or double-tap to reset to 0 dB."
          onPointerDown={startDrag} onPointerMove={moveDrag}
          onLostPointerCapture={() => { gesture.current = null; }}
          onClick={click}>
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
