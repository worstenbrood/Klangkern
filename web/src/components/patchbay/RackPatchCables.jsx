import React, { useRef, useState } from 'react';
import { useJackLayout } from './useJackLayout.js';
import { effectPositionChanged } from '../effects/EffectReorder.jsx';

const minimumCableBend = 26;
const cableBendFactor = 0.4;
const cableVariation = 24;

export function RackJack({ port, label, color, selected, disabled, pick, connect, patchTo }) {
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
    <button type="button" className="patch-jack rack-jack" style={{ '--jack-color': color }} data-rack-port={port} data-patch-point={port}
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

export function RackCables({ panel, links, selected, select, busy, revision }) {
  const [hovered, setHovered] = useState(null);
  const [focused, setFocused] = useState(null);
  const layout = `${revision}|${links.map(({ from, to }) => `${from}:${to}`).join(',')}`;
  const { positions } = useJackLayout(panel, layout, effectPositionChanged);

  const cables = links.flatMap(({ from, to, label, fallback, color, disconnect }) => {
    const start = positions[from];
    const end = positions[to];
    if (!start || !end) return [];
    const bend = Math.max(minimumCableBend, Math.abs(end[1] - start[1]) * cableBendFactor);
    const id = `${from}:${to}`;
    const seed = Array.from(id).reduce((hash, character) => Math.imul(hash, 31) + character.charCodeAt(0), 0);
    const offset = (seed >>> 0) % (2 * cableVariation + 1) - cableVariation;
    const shape = `M${start.join(',')} C${start[0] + offset},${start[1] + bend} ${end[0] + offset},${end[1] - bend} ${end.join(',')}`;
    return [{ id, shape, label, fallback, color, disconnect }];
  });

  return <>
    <svg className="rack-cables" role="group" aria-label="Patch cables">
      {cables.map(({ id, shape, label, disconnect }) => <path key={id} className="rack-cable-target" d={shape} role="button" tabIndex={0} aria-label={label}
          aria-pressed={selected === id} onClick={() => select(id)} onDoubleClick={() => { if (!busy) disconnect(); }}
          onPointerEnter={() => setHovered(id)} onPointerLeave={() => setHovered(null)}
          onFocus={() => setFocused(id)} onBlur={() => setFocused(null)}
          onKeyDown={event => {
            if (['Enter', ' ', 'Delete'].includes(event.key)) event.preventDefault();
            if (event.key === 'Enter' || event.key === ' ') select(id);
            if (event.key === 'Delete' && !busy) disconnect();
          }}>
          <title>{label}</title>
        </path>)}
    </svg>
    <svg className="rack-cables rack-cable-overlay" aria-hidden="true">
      {cables.map(({ id, shape, fallback, color }) => <path key={id} className="rack-cable-line" d={shape} style={{ '--rack-input-color': color }}
        data-highlighted={selected === id || hovered === id || focused === id}
        strokeDasharray={fallback ? '4 5' : undefined} />)}
    </svg>
  </>;
}
