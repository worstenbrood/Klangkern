import React, { useEffect, useRef, useState } from 'react';

const minimumCableBend = 26;
const cableBendFactor = 0.4;

export function RackJack({ port, label, selected, disabled, pick, connect, patchTo }) {
  const dropHandled = useRef(false);

  function startPatch(event) {
    if (event.button !== 0 || !event.isPrimary) return;
    dropHandled.current = false;
    event.currentTarget.setPointerCapture(event.pointerId);
  }

  function finishPatch(event) {
    const source = event.currentTarget;
    if (!source.hasPointerCapture(event.pointerId)) return;
    const target = document.elementFromPoint(event.clientX, event.clientY)?.closest('[data-rack-destination]');
    if (!target || target.disabled || target.closest('.rack-patch') !== source.closest('.rack-patch')) return;
    dropHandled.current = true;
    patchTo(target.dataset.rackPort);
  }

  return (
    <button type="button" className="patch-jack rack-jack" data-rack-port={port}
      data-rack-destination={connect ? '' : undefined}
      aria-label={label} title={label} aria-pressed={pick ? selected : undefined} disabled={disabled}
      onPointerDown={patchTo ? startPatch : undefined} onPointerUp={patchTo ? finishPatch : undefined}
      onClick={event => {
        if (dropHandled.current && event.detail > 0) {
          dropHandled.current = false;
          return;
        }
        if (pick) pick();
        else connect();
      }} />
  );
}

export function RackCables({ panel, links, selected, select, busy, inputCapacity }) {
  const [positions, setPositions] = useState({});
  const layout = links.map(({ from, to }) => `${from}:${to}`).join(',');
  useEffect(() => {
    const element = panel.current;
    if (!element) return;
    function measure() {
      const bounds = element.getBoundingClientRect();
      setPositions(Object.fromEntries(Array.from(element.querySelectorAll('[data-rack-port]'), jack => {
        const rect = jack.getBoundingClientRect();
        return [jack.dataset.rackPort, [rect.left - bounds.left + rect.width / 2, rect.top - bounds.top + rect.height / 2]];
      })));
    }
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    for (const row of element.querySelectorAll('.rack-patch-row')) observer.observe(row);
    return () => observer.disconnect();
  }, [panel, layout]);

  return <svg className="rack-cables" role="group" aria-label="Patch cables">
    {links.map(({ from, to, fallback, disconnect }) => {
      const start = positions[from];
      const end = positions[to];
      if (!start || !end) return null;
      const bend = Math.max(minimumCableBend, Math.abs(end[1] - start[1]) * cableBendFactor);
      const shape = `M${start.join(',')} C${start[0]},${start[1] + bend} ${end[0]},${end[1] - bend} ${end.join(',')}`;
      const source = Number(from.slice(1));
      const destination = Number(to.slice(1));
      const label = `Cable from ${source <= inputCapacity ? `IN ${source}` : `effect ${source - inputCapacity} OUT`} to ${to.startsWith('e') ? `effect ${destination} IN` : `OUT ${destination}`}`;
      const id = `${from}:${to}`;
      return <g key={id} className="rack-cable" data-selected={selected === id}>
        <path className="rack-cable-line" d={shape} strokeDasharray={fallback ? '4 5' : undefined} aria-hidden="true" />
        <path className="rack-cable-target" d={shape} role="button" tabIndex={0} aria-label={label}
          aria-pressed={selected === id} onClick={() => select(id)} onDoubleClick={() => { if (!busy) disconnect(); }}
          onKeyDown={event => {
            if (['Enter', ' ', 'Delete'].includes(event.key)) event.preventDefault();
            if (event.key === 'Enter' || event.key === ' ') select(id);
            if (event.key === 'Delete' && !busy) disconnect();
          }}>
          <title>{label}</title>
        </path>
      </g>;
    })}
  </svg>;
}
