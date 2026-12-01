import React from 'react';

export function EffectEnabled({ label, checked, disabled, onChange }) {
  return (
    <label className="effect-enabled" title={checked ? 'Effect enabled' : 'Effect disabled'}>
      <input type="checkbox" aria-label={label} checked={checked} disabled={disabled}
        onChange={event => onChange(event.target.checked)} />
      <span className="effect-check" aria-hidden="true">
        <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor"
          strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
          <path d="m3 8 3 3 7-7" />
        </svg>
      </span>
    </label>
  );
}
