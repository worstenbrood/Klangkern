import React from 'react';

export function RackIconButton({ label, path, ...props }) {
  return <button type="button" className="mixer-button rack-icon" aria-label={label} title={label} {...props}>
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor"
      strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d={path} />
    </svg>
  </button>;
}
