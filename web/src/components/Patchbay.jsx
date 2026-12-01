import React, { useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { useJackLayout } from './useJackLayout.js';
import './patchbay.css';

const panelWidth = 800;
const panelHeight = 390;
const inputY = 105;
const outputY = 262;
const effectY = 184;
const effectJackOffset = 28;
const maximumCableSlack = 26;
const cableBendFactor = 0.48;
const dragThreshold = 5;
const cableColors = ['#e9a365', '#7ecfb1', '#79adea', '#e48091', '#d2bd6d', '#a8a0ed', '#77c5d0', '#db92d0'];

function cablePath([startX, startY], [endX, endY], horizontal) {
  const distance = horizontal ? endX - startX : endY - startY;
  const bend = distance * cableBendFactor;
  const slack = Math.min(maximumCableSlack, Math.abs(distance) / 4);
  if (horizontal)
    return `M ${startX} ${startY} C ${startX + bend} ${startY + slack}, ${endX - bend} ${endY + slack}, ${endX} ${endY}`;
  return `M ${startX} ${startY} C ${startX + slack} ${startY + bend}, ${endX + slack} ${endY - bend}, ${endX} ${endY}`;
}

function HardwarePortSelect({ label, ports, value, disabled, onChange }) {
  return (
    <select className="patch-port-select" aria-label={label} title={value || label}
      value={value ?? ''} disabled={disabled || !ports} onChange={event => onChange(event.target.value)}>
      <option value="">{ports ? 'Off' : 'No JACK'}</option>
      {ports?.map(port => <option key={port} value={port}>{port.replace(/^system:/, '').replaceAll('_', ' ')}</option>)}
    </select>
  );
}

function PatchJack({ label, color, ...buttonProps }) {
  return (
    <button type="button" className="patch-jack" style={{ '--jack-color': color }} {...buttonProps}>
      <span>{label}</span>
    </button>
  );
}

function PatchCable({ input, start, end, horizontal, preview = false }) {
  if (!start || !end) return null;
  const path = cablePath(start, end, horizontal);
  return (
    <g>
      {!preview && <path className="cable-shadow" d={path} />}
      <path className={preview ? 'drag-cable' : undefined} stroke={cableColors[input - 1]} d={path} />
    </g>
  );
}

function EffectSlot({ output, change }) {
  const { id, effect } = output;
  return (
    <select className="patch-effect-select" aria-label={`Effect for output ${id}`}
      value={effect ?? ''} disabled={effect === undefined}
      onChange={event => change(id, 'effect', Number(event.target.value))}>
      {effect === undefined && <option value="">Unavailable</option>}
      <option value="0">Bypass</option>
      <option value="1">Saturation</option>
    </select>
  );
}

export function Patchbay({ inputs, outputs, capturePorts, playbackPorts, change, effects = false, patchToolbar }) {
  const [selected, setSelected] = useState(null);
  const [drag, setDrag] = useState(null);
  const gesture = useRef(null);
  const panel = useRef(null);
  const layoutKey = `${inputs.length}:${outputs.length}:${effects}`;
  const { positions, horizontal } = useJackLayout(panel, layoutKey);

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
    if (!start.moved && Math.hypot(event.clientX - start.x, event.clientY - start.y) < dragThreshold) return;
    start.moved = true;
    const rect = panel.current.getBoundingClientRect();
    setDrag({
      input: start.input,
      point: [event.clientX - rect.left, event.clientY - rect.top],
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
    if (!target || target.disabled) return;
    const output = outputs.find(channel => channel.id === Number(target?.dataset.outputJack));
    connect(output, start.input);
  }

  const help = (
    <p className={patchToolbar ? 'patch-toolbar-help' : 'patch-help'} aria-live="polite">
      {selected ? `IN ${selected} selected. Choose a muted output.`
        : effects ? 'Mute an output to patch its input. Select Saturation to route through its effect slot.'
        : 'Connect an input jack to a muted output by tapping or dragging. Select hardware per jack.'}
    </p>
  );

  return (
    <section className="mixer-section" aria-label={effects ? 'Effects patchbay' : 'Patchbay'} onKeyDown={event => {
      if (event.key === 'Escape') {
        cancelDrag();
        setSelected(null);
      }
    }}>
      {patchToolbar ? createPortal(help, patchToolbar) : help}
      <div className="patch-scroll">
        <div className={effects ? 'patch-panel' : 'patch-panel patch-panel-hardware'} ref={panel}
          style={{ '--panel-ratio': panelWidth / panelHeight, '--input-row': `${100 * inputY / panelHeight}%`,
            '--output-row': `${100 * outputY / panelHeight}%`,
            '--effect-row': `${100 * effectY / panelHeight}%`,
            '--effect-in-row': `${100 * (effectY - effectJackOffset) / panelHeight}%`,
            '--effect-out-row': `${100 * (effectY + effectJackOffset) / panelHeight}%` }}
          onPointerMove={moveDrag} onPointerUp={finishDrag}
          onPointerCancel={cancelDrag} onLostPointerCapture={cancelDrag}>
          <div className="patch-bank input-jacks" data-patch-bank>
            {inputs.map(({ id, capturePort }) => (
              <div className="patch-input" key={id}>
                {!effects && <HardwarePortSelect label={`Hardware port for input ${id}`} ports={capturePorts} value={capturePort}
                  disabled={outputs.some(output => output.source === id && !output.mute)}
                  onChange={value => change(id, 'capturePort', value)} />}
                <PatchJack label={`IN ${id}`} color={cableColors[id - 1]} aria-label={`Input jack ${id}`}
                data-patch-point={`in-${id}`} aria-pressed={selected === id} onPointerDown={event => startDrag(event, id)}
                onClick={event => {
                  if (event.detail === 0) setSelected(current => current === id ? null : id);
                }} />
              </div>
            ))}
          </div>
          <svg className="patch-cables" aria-hidden="true">
            {outputs.filter(({ source }) => inputs.some(input => input.id === source)).map(({ id, source, effect }) => (
              effects && effect === 1
                ? <React.Fragment key={id}>
                    <PatchCable input={source} start={positions[`in-${source}`]} end={positions[`effect-in-${id}`]} />
                    <PatchCable input={source} start={positions[`effect-out-${id}`]} end={positions[`out-${id}`]} />
                  </React.Fragment>
                : <PatchCable key={id} input={source} start={positions[`in-${source}`]} end={positions[`out-${id}`]}
                    horizontal={horizontal} />
            ))}
            {drag && <PatchCable preview input={drag.input} start={positions[`in-${drag.input}`]}
              end={drag.point} horizontal={horizontal} />}
          </svg>
          {effects && (
            <>
              <div className="patch-bank effect-slot-row">
                {outputs.map(output => <EffectSlot key={output.id} output={output} change={change} />)}
              </div>
              <div className="patch-bank effect-in-jacks" data-patch-bank>
                {outputs.map(output => (
                  <button key={output.id} type="button" className="patch-jack effect-jack"
                    data-output-jack={output.id} data-patch-point={`effect-in-${output.id}`}
                    aria-label={`Effect input for output ${output.id}`}
                    disabled={output.effect !== 1 || !output.mute || output.source === undefined}
                    onClick={() => connect(output, selected)} />
                ))}
              </div>
              <div className="patch-bank effect-out-jacks" data-patch-bank>
                {outputs.map(output => <span key={output.id} className="patch-jack effect-jack"
                  data-patch-point={`effect-out-${output.id}`} role="img"
                  aria-label={`Effect output for OUT ${output.id}`} title={`Effect OUT → OUT ${output.id}`}
                  data-bypass={output.effect !== 1} />)}
              </div>
            </>
          )}
          <div className="patch-bank output-jacks" data-patch-bank>
            {outputs.map(channel => {
              const { id, source, mute, playbackPort } = channel;
              const editable = mute && source !== undefined;
              return (
                <div className="patch-output" key={id}>
                  <PatchJack label={`OUT ${id}`} color={cableColors[source - 1]} data-output-jack={id}
                    data-patch-point={`out-${id}`}
                    aria-label={`Output jack ${id}, ${source ? `connected to input ${source}` : 'disconnected'}`}
                    disabled={!editable} onClick={() => connect(channel, selected)} />
                  <div className="patch-output-controls">
                    <div className="patch-output-actions">
                      <button type="button" className="patch-mute"
                        aria-label={`Mute output ${id}`} aria-pressed={mute}
                        onClick={() => change(id, 'mute', !mute)}>M</button>
                      <button type="button" className="patch-disconnect"
                        aria-label={`Disconnect output ${id}`} disabled={!editable || !source}
                        onClick={() => change(id, 'source', 0)}>
                        {editable ? 'Unplug' : 'Locked'}
                      </button>
                    </div>
                    {!effects && <HardwarePortSelect label={`Hardware port for output ${id}`} ports={playbackPorts}
                      value={playbackPort} disabled={!mute} onChange={value => change(id, 'playbackPort', value)} />}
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
