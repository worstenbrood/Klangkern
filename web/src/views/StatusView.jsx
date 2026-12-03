import React from 'react';
import './status-view.css';

const groupNames = {
  services: 'Services',
  linuxAudio: 'Linux VST3 audio',
  windowsAudio: 'Windows VST3 audio',
  linuxEditors: 'Linux VST3 editors',
  windowsEditors: 'Windows VST3 editors',
  scanners: 'Plug-in scanners',
};
const activityLabels = {
  running: 'Running',
  paused: 'Paused',
  bypassed: 'Bypassed',
  starting: 'Starting',
  unavailable: 'Unavailable',
};
const bytesPerMiB = 1024 ** 2;
const memoryNumber = new Intl.NumberFormat(undefined, { maximumFractionDigits: 1 });

function WorkerGroup({ kind, workers }) {
  return (
    <section className="worker-group" aria-labelledby={`worker-group-${kind}`}>
      <header className="worker-group-heading">
        <h2 id={`worker-group-${kind}`}>{groupNames[kind]}</h2>
        <span>{workers.length}</span>
      </header>
      {workers.length ? (
        <table className="worker-table">
          <thead><tr><th scope="col">Worker</th><th scope="col">Status</th><th scope="col">PID</th>
            <th scope="col" title="Proportional resident memory">RAM</th></tr></thead>
          <tbody>
            {workers.map(({ name, activity, pid, ramBytes }, index) => (
              <tr key={pid ?? `${name}-${index}`}>
                <th scope="row">{name}</th>
                <td><span className="worker-activity" data-activity={activity}>{activityLabels[activity]}</span></td>
                <td>{pid ?? '—'}</td>
                <td>{ramBytes == null ? '—' : `${memoryNumber.format(ramBytes / bytesPerMiB)} MiB`}</td>
              </tr>
            ))}
          </tbody>
        </table>
      ) : <p className="worker-empty">No workers active.</p>}
    </section>
  );
}

export default function StatusView({ workerStatus }) {
  if (workerStatus === undefined) return <p className="view-loading" role="status">Loading worker status…</p>;
  if (workerStatus === null) return <p className="mixer-error" role="status">Worker status is unavailable.</p>;
  return <div className="worker-status">
    {workerStatus.filter(group => groupNames[group.kind]).map(group => <WorkerGroup key={group.kind} {...group} />)}
  </div>;
}
