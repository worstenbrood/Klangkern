import React, { useRef, useState } from 'react';
import { LevelMeter } from './LevelMeter.jsx';
import { steppedValue, ValueEditor } from './ValueEditor.jsx';
import './mixer-controls.css';

const volumeRange = { min: 0, max: 1, step: 0.01, reset: 1 };
const formatVolume = value => `${Math.round(value * 100)}%`;

export function VolumeFader({
  value, onChange, label = 'Volume', accessibleLabel = label,
  disabled = false, peak, meterLabel = 'Output level',
}) {
  const [editorOpen, setEditorOpen] = useState(false);
  const range = useRef(null);
  const pointer = useRef('');
  const gesture = useRef(null);

  function drag(y) {
    const active = gesture.current;
    const fraction = (active.bottom - y) / active.travel;
    const { min, max, step } = volumeRange;
    const next = steppedValue(fraction, min, max, step);
    if (next === active.lastValue) return;
    active.lastValue = next;
    onChange(next);
  }

  function startDrag(event) {
    if (disabled || !event.isPrimary || event.button !== 0) return;
    pointer.current = event.pointerType;
    if (event.pointerType !== 'mouse') return;
    event.preventDefault();
    const track = event.currentTarget;
    const bounds = track.getBoundingClientRect();
    const thumb = parseFloat(window.getComputedStyle(track).getPropertyValue('--fader-thumb-height'));
    gesture.current = { bottom: bounds.bottom - thumb / 2, travel: Math.max(1, bounds.height - thumb), lastValue: value };
    track.setPointerCapture(event.pointerId);
    range.current.focus({ preventScroll: true });
    drag(event.clientY);
  }

  return (
    <div className="volume-control">
      <span>{label}</span>
      <span className="fader">
        {peak !== undefined && <LevelMeter peak={peak} label="OUT" accessibleLabel={meterLabel} />}
        <span className="fader-track" onPointerDown={startDrag}
          onPointerMove={event => {
            if (!disabled && gesture.current && event.currentTarget.hasPointerCapture(event.pointerId))
              drag(event.clientY);
          }}
          onLostPointerCapture={() => { gesture.current = null; }}
          onClick={() => { if (!disabled && pointer.current !== 'mouse') setEditorOpen(true); }}>
          <input ref={range} aria-label={accessibleLabel} type="range"
            min={volumeRange.min} max={volumeRange.max} step={volumeRange.step}
            value={value} disabled={disabled} onChange={event => onChange(event.target.valueAsNumber)}
            onKeyDown={event => {
              if (event.key === 'Enter') {
                event.preventDefault();
                setEditorOpen(true);
              }
            }} />
        </span>
      </span>
      <output>{formatVolume(value)}</output>
      {editorOpen && <ValueEditor {...volumeRange} label={accessibleLabel} value={value} formatValue={formatVolume}
        disabled={disabled} apply={onChange} close={() => setEditorOpen(false)} />}
    </div>
  );
}
