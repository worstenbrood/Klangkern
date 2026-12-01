import React, { useEffect, useId, useRef, useState } from 'react';
import './mixer-controls.css';

const gainDragSensitivity = { normal: 0.005, fine: 0.001 };
const tapTolerance = 6;
const doubleTapWindow = 300;

function steppedValue(value, min, max, step) {
  const stepped = Number((min + Math.round((value - min) / step) * step).toFixed(6));
  return Math.max(min, Math.min(max, stepped));
}

function RotaryValueEditor({ label, value, min, max, step, reset, formatValue, disabled, apply, close }) {
  const dialog = useRef(null);
  const heading = useId();
  const [draft, setDraft] = useState(value);

  useEffect(() => {
    // Let the browser finish the touch gesture before the dialog takes focus.
    const frame = requestAnimationFrame(() => dialog.current.showModal());
    return () => cancelAnimationFrame(frame);
  }, []);

  function adjust(delta) {
    setDraft(current => steppedValue(current + delta, min, max, step));
  }

  return (
    <dialog ref={dialog} className="rotary-editor" aria-labelledby={heading} onClose={close}>
      <form onSubmit={event => {
        event.preventDefault();
        if (disabled) return;
        if (draft !== value) apply(draft);
        dialog.current.close();
      }}>
        <h2 id={heading}>{label}</h2>
        <output>{formatValue(draft)}</output>
        <input type="range" aria-label={label} aria-valuetext={formatValue(draft)}
          min={min} max={max} step={step} value={draft} disabled={disabled}
          onChange={event => setDraft(event.target.valueAsNumber)} />
        <div className="rotary-editor-adjust">
          <button type="button" className="mixer-button" aria-label="Decrease one step"
            disabled={disabled || draft <= min} onClick={() => adjust(-step)}>−</button>
          <button type="button" className="mixer-button" disabled={disabled || draft === reset}
            onClick={() => setDraft(reset)}>Reset</button>
          <button type="button" className="mixer-button" aria-label="Increase one step"
            disabled={disabled || draft >= max} onClick={() => adjust(step)}>+</button>
        </div>
        <div className="rotary-editor-actions">
          <button type="button" className="mixer-button" onClick={() => dialog.current.close()}>Cancel</button>
          <button type="submit" className="mixer-button" disabled={disabled}>Apply</button>
        </div>
      </form>
    </dialog>
  );
}

export function RotaryKnob({
  value, onChange, label, accessibleLabel = label, disabled = false,
  min, max, step, reset, formatValue, resetHint, dragSensitivity, onCommit,
}) {
  const drag = useRef(null);
  const range = useRef(null);
  const pointerType = useRef('');
  const pendingTap = useRef(null);
  const [editorOpen, setEditorOpen] = useState(false);
  const angle = (value - min) / (max - min) * 270 - 135;
  const displayValue = formatValue(value);

  useEffect(() => () => clearTimeout(pendingTap.current), []);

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
      touch, moved: false, tap: touch, secondTap, startedAt: event.timeStamp,
      value, sent: value, initial: value,
    };
  }

  function moveDrag(event) {
    const active = drag.current;
    if (!active || active.pointerId !== event.pointerId) return;
    if (active.touch && !active.moved) {
      const verticalDistance = Math.abs(event.clientY - active.y);
      if (Math.abs(event.clientX - active.x) >= tapTolerance || verticalDistance >= tapTolerance) active.tap = false;
      if (verticalDistance < tapTolerance) return;
      active.moved = true;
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
      <span className="knob" style={{ '--angle': `${angle}deg` }} title={resetHint}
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
      {editorOpen && <RotaryValueEditor label={accessibleLabel} value={value} min={min} max={max}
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
