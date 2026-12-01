import React, { useEffect, useId, useRef, useState } from 'react';

export function steppedValue(value, min, max, step) {
  const stepped = Number((min + Math.round((value - min) / step) * step).toFixed(6));
  return Math.max(min, Math.min(max, stepped));
}

export function ValueEditor({ label, value, min, max, step, reset, formatValue, disabled, apply, close }) {
  const dialog = useRef(null);
  const heading = useId();
  const [draft, setDraft] = useState(null);
  const currentValue = draft ?? value;

  useEffect(() => {
    // Let the browser finish the touch gesture before the dialog takes focus.
    const frame = requestAnimationFrame(() => dialog.current.showModal());
    return () => cancelAnimationFrame(frame);
  }, []);

  function adjust(delta) {
    setDraft(current => steppedValue((current ?? value) + delta, min, max, step));
  }

  return (
    <dialog ref={dialog} className="mixer-dialog value-editor" aria-labelledby={heading} onClose={close}>
      <form onSubmit={event => {
        event.preventDefault();
        if (disabled) return;
        if (draft !== null && draft !== value) apply(draft);
        dialog.current.close();
      }}>
        <h2 id={heading}>{label}</h2>
        <output>{formatValue(currentValue)}</output>
        <input type="range" aria-label={label} aria-valuetext={formatValue(currentValue)}
          min={min} max={max} step={step} value={currentValue} disabled={disabled}
          onChange={event => setDraft(event.target.valueAsNumber)} />
        <div className="value-editor-adjust">
          <button type="button" className="mixer-button" aria-label="Decrease one step"
            disabled={disabled || currentValue <= min} onClick={() => adjust(-step)}>−</button>
          <button type="button" className="mixer-button" disabled={disabled || currentValue === reset}
            onClick={() => setDraft(reset)}>Reset</button>
          <button type="button" className="mixer-button" aria-label="Increase one step"
            disabled={disabled || currentValue >= max} onClick={() => adjust(step)}>+</button>
        </div>
        <div className="value-editor-actions">
          <button type="button" className="mixer-button" onClick={() => dialog.current.close()}>Cancel</button>
          <button type="submit" className="mixer-button" disabled={disabled}>Apply</button>
        </div>
      </form>
    </dialog>
  );
}
