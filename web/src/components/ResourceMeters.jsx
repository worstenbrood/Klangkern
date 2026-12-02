import React from 'react';

const warningThreshold = 80;
const criticalThreshold = 90;
const bytesPerGibibyte = 1024 ** 3;

function ResourceMeter({ percent, label, value, description }) {
  const load = Number.isFinite(percent) ? Math.min(100, Math.max(0, percent)) : null;
  const state = load > criticalThreshold ? 'critical' : load > warningThreshold ? 'warning' : 'normal';
  return (
    <div className="resource-meter">
      <div className="resource-meter-track" role="meter" aria-label={label}
        aria-valuemin={0} aria-valuemax={100} aria-valuenow={load ?? undefined}
        aria-valuetext={description ?? 'Unavailable'}>
        <div className="resource-meter-fill" data-state={state} style={{ width: `${load ?? 0}%` }} />
      </div>
      <span className="resource-meter-value">{value}</span>
    </div>
  );
}

export function ResourceMeters({ cpu, memory }) {
  const { usedBytes, totalBytes } = memory ?? {};
  const validMemory = Number.isFinite(totalBytes) && totalBytes > 0
    && Number.isFinite(usedBytes) && usedBytes >= 0 && usedBytes <= totalBytes;
  const used = validMemory ? (usedBytes / bytesPerGibibyte).toFixed(1) : null;
  const total = validMemory ? (totalBytes / bytesPerGibibyte).toFixed(1) : null;
  const cpuValue = Number.isFinite(cpu) ? `${cpu.toFixed(1)}%` : null;
  return (
    <div className="resource-meters">
      <ResourceMeter label="CPU load" percent={cpu} value={`CPU ${cpuValue ?? '—'}`} description={cpuValue} />
      <ResourceMeter label="Memory usage" percent={validMemory ? usedBytes / totalBytes * 100 : null}
        value={validMemory ? <>RAM <span className="resource-memory-amount">{used}/{total} GiB</span></> : 'RAM —'}
        description={validMemory ? `${used} GiB used out of ${total} GiB` : null} />
    </div>
  );
}
