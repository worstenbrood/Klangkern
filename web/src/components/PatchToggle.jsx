import React from 'react';

export function PatchToggle({ shown, href, followLink, backLabel = 'Back to mixer' }) {
  const label = shown ? backLabel : 'Open patchbay';
  return (
    <a href={href} className="mixer-button mixer-link patch-toggle" data-active={shown}
      aria-label={label} title={label} onClick={event => followLink(event, href)}>
      <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor"
        strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        {shown
          ? <path d="M5 3v6m0 4v8m7-18v11m0 4v3m7-18v3m0 4v11M3 9h4v4H3zm7 5h4v4h-4zm7-8h4v4h-4z" />
          : <path d="M5 3v2m4-2v2M4 5h6v3a3 3 0 0 1-3 3 3 3 0 0 1-3-3zm3 6v4a4 4 0 0 0 8 0v-2m-2 0h4V9h-4zm1-4V7m2 2V7" />}
      </svg>
    </a>
  );
}
