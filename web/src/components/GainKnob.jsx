import React, { useRef } from 'react';
import './mixer-controls.css';

const gainDragSensitivity = { normal: 0.005, fine: 0.001 };

export function RotaryKnob({
  value, onChange, label, accessibleLabel = label, disabled = false,
  min, max, step, reset, displayValue, resetHint, dragSensitivity,
}) {
  const drag = useRef(null);
  const angle = (value - min) / (max - min) * 270 - 135;

  function startDrag(event) {
    if (!dragSensitivity || !event.isPrimary || event.button !== 0) return;
    event.preventDefault();
    event.currentTarget.focus();
    event.currentTarget.setPointerCapture(event.pointerId);
    drag.current = { pointerId: event.pointerId, y: event.clientY, value, sent: value };
  }

  function moveDrag(event) {
    const active = drag.current;
    if (!active || active.pointerId !== event.pointerId) return;
    const sensitivity = event.shiftKey ? dragSensitivity.fine : dragSensitivity.normal;
    active.value = Math.max(min, Math.min(max, active.value + (active.y - event.clientY) * sensitivity));
    active.y = event.clientY;
    const next = Number((min + Math.round((active.value - min) / step) * step).toFixed(6));
    if (next === active.sent) return;
    active.sent = next;
    onChange(next);
  }

  function endDrag(event) {
    if (drag.current?.pointerId === event.pointerId) drag.current = null;
  }

  return (
    <div className="gain-control">
      <span>{label}</span>
      <span className="knob" style={{ '--angle': `${angle}deg` }}>
        <input className={dragSensitivity ? 'relative-knob' : undefined}
          aria-label={accessibleLabel} aria-valuetext={displayValue} title={resetHint}
          type="range" min={min} max={max} step={step} value={value} disabled={disabled}
          onChange={event => onChange(Number(event.target.value))}
          onPointerDown={startDrag} onPointerMove={moveDrag} onPointerUp={endDrag}
          onPointerCancel={endDrag} onLostPointerCapture={endDrag}
          onDoubleClick={() => onChange(reset)} />
      </span>
      <output>{displayValue}</output>
    </div>
  );
}

export function GainKnob({ label = 'Gain', ...props }) {
  return <RotaryKnob {...props} label={label} min={0} max={2} step={0.01} reset={1}
    dragSensitivity={gainDragSensitivity} displayValue={`${props.value.toFixed(2)}×`}
    resetHint="Drag up or down. Hold Shift for finer adjustment. Double-click to reset gain to 1.00×." />;
}
