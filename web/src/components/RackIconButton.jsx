import React from 'react';

export const unplugIconPath = 'M7 3v4m4-4v4M5 7h8v2a4 4 0 0 1-8 0zm4 6v8m6-4 5 5m0-5-5 5';

export function RackIconButton({ label, path, ...props }) {
  return <button type="button" className="mixer-button rack-icon" aria-label={label} title={label} {...props}>
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor"
      strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d={path} />
    </svg>
  </button>;
}
