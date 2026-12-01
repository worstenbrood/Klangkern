import React, { useEffect, useRef, useState } from 'react';
import { steppedValue, ValueEditor } from './ValueEditor.jsx';
import './mixer-controls.css';

const gainDragSensitivity = { normal: 0.005, fine: 0.001 };
const tapTolerance = 6;
const doubleTapWindow = 300;

export function RotaryKnob({
  value, onChange, label, accessibleLabel = label, disabled = false,
  min, max, step, reset, formatValue, resetHint, dragSensitivity, onCommit,
}) {
  const drag = useRef(null);
  const knob = useRef(null);
  const range = useRef(null);
  const pointerType = useRef('');
  const pendingTap = useRef(null);
  const [editorOpen, setEditorOpen] = useState(false);
  const angle = (value - min) / (max - min) * 270 - 135;
  const displayValue = formatValue(value);

  useEffect(() => () => clearTimeout(pendingTap.current), []);

  useEffect(() => {
    const element = knob.current;
    function adjustWithWheel(event) {
      if (disabled || editorOpen || drag.current || document.activeElement !== range.current
          || event.ctrlKey || event.metaKey || !event.deltaY || !event.cancelable) return;
      event.preventDefault();
      const next = steppedValue(value - Math.sign(event.deltaY) * step, min, max, step);
      if (next === value) return;
      onChange(next);
      onCommit?.(next);
    }

    element.addEventListener('wheel', adjustWithWheel, { passive: false });
    return () => element.removeEventListener('wheel', adjustWithWheel);
  }, [disabled, editorOpen, value, min, max, step, onChange, onCommit]);

  function startDrag(event) {
    if (!dragSensitivity || disabled || !event.isPrimary || event.button !== 0) return;
    pointerType.current = event.pointerType;
    const touch = event.pointerType === 'touch' || event.pointerType === 'pen';
    const secondTap = touch && pendingTap.current !== null;
    clearTimeout(pendingTap.current);
    pendingTap.current = null;
    if (!touch) {
      event.preventDefault();
      range.current.focus({ preventScroll: true });
    }
    event.currentTarget.setPointerCapture(event.pointerId);
    drag.current = {
      pointerId: event.pointerId, x: event.clientX, y: event.clientY,
      touch, tap: touch, secondTap, startedAt: event.timeStamp,
      value, sent: value, initial: value,
    };
  }

  function moveDrag(event) {
    const active = drag.current;
    if (!active || active.pointerId !== event.pointerId) return;
    if (active.touch) {
      if (Math.abs(event.clientX - active.x) >= tapTolerance || Math.abs(event.clientY - active.y) >= tapTolerance)
        active.tap = false;
      return;
    }
    const sensitivity = event.shiftKey ? dragSensitivity.fine : dragSensitivity.normal;
    active.value = Math.max(min, Math.min(max, active.value + (active.y - event.clientY) * sensitivity));
    active.y = event.clientY;
    const next = steppedValue(active.value, min, max, step);
    if (next === active.sent) return;
    active.sent = next;
    onChange(next);
  }

  function endDrag(event) {
    const active = drag.current;
    if (active?.pointerId !== event.pointerId) return;
    drag.current = null;
    if (active.sent !== active.initial) onCommit?.(active.sent);
    if (!active.tap || event.type !== 'pointerup' || disabled) return;
    if (active.secondTap && event.timeStamp - active.startedAt <= doubleTapWindow) {
      if (value !== reset) setValue(reset);
      return;
    }
    pendingTap.current = setTimeout(() => {
      pendingTap.current = null;
      if (range.current && !range.current.disabled) setEditorOpen(true);
    }, doubleTapWindow);
  }

  function setValue(next) {
    onChange(next);
    onCommit?.(next);
  }

  return (
    <div className="gain-control">
      <span>{label}</span>
      <span ref={knob} className="knob" style={{ '--angle': `${angle}deg` }}
        title={[resetHint, 'Click to select, then scroll to adjust.'].filter(Boolean).join(' ')}
        onPointerDown={startDrag} onPointerMove={moveDrag} onPointerUp={endDrag}
        onPointerCancel={endDrag} onLostPointerCapture={endDrag}
        onDoubleClick={() => {
          if (!disabled && (!dragSensitivity || pointerType.current === 'mouse')) setValue(reset);
        }}>
        <input ref={range} className={dragSensitivity ? 'relative-knob' : undefined}
          aria-label={accessibleLabel} aria-valuetext={displayValue}
          type="range" min={min} max={max} step={step} value={value} disabled={disabled}
          onChange={event => setValue(Number(event.target.value))}
          onKeyDown={event => {
            if (event.key === 'Enter') {
              event.preventDefault();
              setEditorOpen(true);
            }
          }} />
      </span>
      <output>{displayValue}</output>
      {editorOpen && <ValueEditor label={accessibleLabel} value={value} min={min} max={max}
        step={step} reset={reset} formatValue={formatValue} disabled={disabled}
        apply={setValue} close={() => setEditorOpen(false)} />}
    </div>
  );
}

export function GainKnob({ label = 'Gain', ...props }) {
  return <RotaryKnob {...props} label={label} min={0} max={2} step={0.01} reset={1}
    dragSensitivity={gainDragSensitivity} formatValue={value => `${value.toFixed(2)}×`}
    resetHint="Drag up or down. Hold Shift for finer adjustment. Double-click to reset gain to 1.00×." />;
}
