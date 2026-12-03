import React from 'react';

export function EffectEnabled({ label, checked, disabled, onChange }) {
  return (
    <label className="effect-enabled" title={checked ? 'Effect enabled' : 'Effect disabled'}>
      <input type="checkbox" role="switch" aria-label={label} checked={checked} disabled={disabled}
        onChange={event => onChange(event.target.checked)} />
      <span className="effect-rocker" aria-hidden="true">
        <span className="effect-rocker-off">O</span>
        <span className="effect-rocker-on">I</span>
      </span>
    </label>
  );
}
