import React, { useRef, useState } from 'react';
import './patchbay.css';

const panelWidth = 800;
const panelHeight = 350;
const inputY = 80;
const outputY = 262;
const cableColors = ['#e9a365', '#7ecfb1', '#79adea', '#e48091', '#d2bd6d', '#a8a0ed', '#77c5d0', '#db92d0'];

function jackX(id) {
  return (id - 0.5) * panelWidth / cableColors.length;
}

function cablePath(input, endX, endY) {
  const startX = jackX(input);
  const bend = Math.max(28, Math.abs(endY - inputY) * 0.48);
  return `M ${startX} ${inputY} C ${startX + 26} ${inputY + bend}, ${endX + 20} ${endY - bend}, ${endX} ${endY}`;
}

function PatchJack({ label, color, children, ...buttonProps }) {
  return (
    <button type="button" className="patch-jack" style={{ '--jack-color': color }} {...buttonProps}>
      <span>{label}</span>
      {children}
    </button>
  );
}

function PatchCable({ input, endX, endY, preview = false }) {
  const path = cablePath(input, endX, endY);
  return (
    <g>
      {!preview && <path className="cable-shadow" d={path} />}
      <path className={preview ? 'drag-cable' : undefined} stroke={cableColors[input - 1]} d={path} />
    </g>
  );
}

export function Patchbay({ channels, change }) {
  const [selected, setSelected] = useState(null);
  const [drag, setDrag] = useState(null);
  const gesture = useRef(null);
  const panel = useRef(null);

  function connect(output, input) {
    if (!input || !output?.mute || output.source === undefined) return;
    if (output.source !== input) change(output.id, 'source', input);
    setSelected(null);
  }

  function startDrag(event, input) {
    if (!event.isPrimary || event.button !== 0) return;
    gesture.current = { input, pointerId: event.pointerId, x: event.clientX, y: event.clientY, moved: false };
    panel.current.setPointerCapture(event.pointerId);
  }

  function moveDrag(event) {
    const start = gesture.current;
    if (!start || start.pointerId !== event.pointerId) return;
    if (!start.moved && Math.hypot(event.clientX - start.x, event.clientY - start.y) < 5) return;
    start.moved = true;
    const rect = panel.current.getBoundingClientRect();
    setDrag({
      input: start.input,
      x: (event.clientX - rect.left) / rect.width * panelWidth,
      y: (event.clientY - rect.top) / rect.height * panelHeight,
    });
  }

  function cancelDrag() {
    gesture.current = null;
    setDrag(null);
  }

  function finishDrag(event) {
    const start = gesture.current;
    if (!start || start.pointerId !== event.pointerId) return;
    cancelDrag();
    if (!start.moved) {
      setSelected(current => current === start.input ? null : start.input);
      return;
    }

    const target = document.elementFromPoint(event.clientX, event.clientY)?.closest('[data-output-jack]');
    const output = channels.find(channel => channel.id === Number(target?.dataset.outputJack));
    connect(output, start.input);
  }

  return (
    <section className="mixer-section" aria-labelledby="patch-heading" onKeyDown={event => {
      if (event.key === 'Escape') {
        cancelDrag();
        setSelected(null);
      }
    }}>
      <h2 id="patch-heading">Patchbay · Rear panel</h2>
      <p className="patch-help" aria-live="polite">
        {selected ? `IN ${selected} selected. Choose a muted output.` : 'Drag from an input to a muted output, or select both jacks.'}
      </p>
      <div className="patch-scroll">
        <div className="patch-panel" ref={panel} onPointerMove={moveDrag} onPointerUp={finishDrag}
          onPointerCancel={cancelDrag} onLostPointerCapture={cancelDrag}>
          <div className="patch-bank input-jacks">
            {channels.map(({ id }) => (
              <PatchJack key={id} label={`IN ${id}`} color={cableColors[id - 1]} aria-label={`Input jack ${id}`}
                aria-pressed={selected === id} onPointerDown={event => startDrag(event, id)}
                onClick={event => {
                  if (event.detail === 0) setSelected(current => current === id ? null : id);
                }} />
            ))}
          </div>
          <svg className="patch-cables" viewBox={`0 0 ${panelWidth} ${panelHeight}`} aria-hidden="true">
            {channels.filter(({ source }) => source > 0).map(({ id, source }) => (
              <PatchCable key={id} input={source} endX={jackX(id)} endY={outputY} />
            ))}
            {drag && <PatchCable preview input={drag.input} endX={drag.x} endY={drag.y} />}
          </svg>
          <div className="patch-bank output-jacks">
            {channels.map(channel => {
              const { id, source, mute } = channel;
              const editable = mute && source !== undefined;
              return (
                <div className="patch-output" key={id}>
                  <PatchJack label={`OUT ${id}`} color={cableColors[source - 1]} data-output-jack={id}
                    aria-label={`Output jack ${id}, ${source ? `connected to input ${source}` : 'disconnected'}`}
                    disabled={!editable} onClick={() => connect(channel, selected)} />
                  <div className="patch-output-controls">
                    <button type="button" className="patch-mute"
                      aria-label={`Mute output ${id}`} aria-pressed={mute}
                      onClick={() => change(id, 'mute', !mute)}>M</button>
                    <button type="button" className="patch-disconnect"
                      aria-label={`Disconnect output ${id}`} disabled={!editable || !source}
                      onClick={() => change(id, 'source', 0)}>
                      {editable ? 'Unplug' : 'Locked'}
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      </div>
    </section>
  );
}
