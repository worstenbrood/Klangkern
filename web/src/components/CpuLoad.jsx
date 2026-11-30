import React from 'react';

const warningThreshold = 80;
const criticalThreshold = 90;

export function CpuLoad({ percent }) {
  const load = Number.isFinite(percent) ? Math.min(100, Math.max(0, percent)) : null;
  const state = load > criticalThreshold ? 'critical' : load > warningThreshold ? 'warning' : 'normal';
  return (
    <div className="cpu-load">
      <div className="cpu-load-track" role="meter" aria-label="CPU load"
        aria-valuemin={0} aria-valuemax={100} aria-valuenow={load ?? undefined}
        aria-valuetext={load === null ? 'Unavailable' : `${load.toFixed(1)}%`}>
        <div className="cpu-load-fill" data-state={state} style={{ width: `${load ?? 0}%` }} />
      </div>
      <span className="cpu-load-value">CPU {load === null ? '—' : `${load.toFixed(1)}%`}</span>
    </div>
  );
}
