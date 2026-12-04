import React, { useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { channelPairLabel, groupMixerChannels, stereoSide } from '../../audio/mixerChannels.js';
import { inputColor } from './patchbayColors.js';
import { RackIconButton, unplugIconPath } from '../effects/RackIconButton.jsx';
import { disconnectedRoute } from '../effects/rackSlots.js';
import { useJackLayout } from './useJackLayout.js';
import './patchbay.css';

const panelWidth = 800;
const panelHeight = 390;
const inputY = 105;
const outputY = 262;
const maximumCableSlack = 26;
const cableBendFactor = 0.48;
const dragThreshold = 5;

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

function HardwarePorts({ channels, direction, ports, disabled, change }) {
  const field = direction === 'input' ? 'capturePort' : 'playbackPort';
  const selects = channels.map((channel, index) => {
    const side = channels.length === 2 ? ` (${stereoSide(index)})` : '';
    return <HardwarePortSelect key={channel.id} label={`Hardware port for ${direction} ${channel.id}${side}`}
      ports={ports} value={channel[field]} disabled={disabled(channel)}
      onChange={value => change(channel.id, field, value)} />;
  });
  return selects.length === 1 ? selects[0] : <div className="patch-port-pair">{selects}</div>;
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
      <path className={preview ? 'drag-cable' : undefined} stroke={inputColor(input)} d={path} />
    </g>
  );
}

export function Patchbay({ inputs, outputs, capturePorts, playbackPorts, change, patchToolbar, stereoMixer, rack, saveRack, rackBusy }) {
  const [selected, setSelected] = useState(null);
  const [drag, setDrag] = useState(null);
  const gesture = useRef(null);
  const panel = useRef(null);
  const inputGroups = groupMixerChannels(inputs, stereoMixer);
  const outputGroups = groupMixerChannels(outputs, stereoMixer);
  const inputGroupByChannel = new Map(inputGroups.flatMap(group => group.map(channel => [channel.id, group[0].id])));
  const layoutKey = `${inputGroups.length}:${outputGroups.length}`;
  const { positions, horizontal } = useJackLayout(panel, layoutKey);
  const offRoute = rack ? disconnectedRoute(rack) : null;
  const rackRoute = id => rack?.routes[id - 1] ?? 0;
  const usesEffects = id => Boolean(rackRoute(id)) && rackRoute(id) !== offRoute;

  function disconnect(group) {
    const effects = new Set(group.filter(({ id }) => usesEffects(id)).map(({ id }) => id - 1));
    if (effects.size && rackBusy) return;
    if (effects.size) saveRack({ ...rack, routes: rack.routes.map((route, index) => effects.has(index) ? offRoute : route) });
    group.forEach(({ id, source }) => {
      if (source && rackRoute(id) === 0) change(id, 'source', 0);
    });
  }

  async function connect(output, inputId) {
    const input = inputGroups.find(group => group[0].id === inputId);
    if (!input || !output || input.length !== output.length || output.some(channel => channel.source === undefined)) return;
    const overrides = new Set(output.filter(({ id }) => rackRoute(id) !== 0).map(({ id }) => id - 1));
    if (overrides.size && rackBusy) return;
    setSelected(null);
    const changed = await Promise.all(output.map((channel, side) =>
      channel.source === input[side].id || change(channel.id, 'source', input[side].id)));
    if (overrides.size && changed.every(Boolean)) {
      saveRack({ ...rack, routes: rack.routes.map((route, index) => overrides.has(index) ? 0 : route) });
    }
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
    const output = outputGroups.find(group => group[0].id === Number(target.dataset.outputJack));
    connect(output, start.input);
  }

  const help = (
    <p className={patchToolbar ? 'patch-toolbar-help' : 'patch-help'} aria-live="polite">
      {selected ? `IN ${channelPairLabel(inputGroups.find(group => group[0].id === selected) ?? [])} selected. Choose an output.`
        : stereoMixer ? 'Connect stereo pairs by tapping or dragging. Hardware ports remain selectable per side.'
          : 'Connect an input jack to an output by tapping or dragging. Select hardware per jack.'}
    </p>
  );

  return (
    <section className="mixer-section" aria-label="Patchbay" onKeyDown={event => {
      if (event.key === 'Escape') {
        cancelDrag();
        setSelected(null);
      }
    }}>
      {patchToolbar ? createPortal(help, patchToolbar) : help}
      <div className="patch-scroll">
        <div className="patch-panel patch-panel-hardware" data-stereo={stereoMixer || undefined} ref={panel}
          style={{ '--panel-ratio': panelWidth / panelHeight, '--input-row': `${100 * inputY / panelHeight}%`,
            '--output-row': `${100 * outputY / panelHeight}%`,
            '--patch-bank-columns': stereoMixer ? Math.max(inputGroups.length, outputGroups.length, 1) : undefined }}
          onPointerMove={moveDrag} onPointerUp={finishDrag}
          onPointerCancel={cancelDrag} onLostPointerCapture={cancelDrag}>
          <div className="patch-bank input-jacks" data-patch-bank>
            {inputGroups.map(group => {
              const { id } = group[0];
              const label = channelPairLabel(group);
              return (
                <div className="patch-input" key={id}>
                  <HardwarePorts channels={group} direction="input" ports={capturePorts} change={change}
                    disabled={channel => outputs.some(output => output.source === channel.id && !output.mute)} />
                  <PatchJack label={`IN ${label}`} color={inputColor(id)} aria-label={`Input jack ${label}`}
                    data-patch-point={`in-${id}`} aria-pressed={selected === id} onPointerDown={event => startDrag(event, id)}
                    onClick={event => {
                      if (event.detail === 0) setSelected(current => current === id ? null : id);
                    }} />
                </div>
              );
            })}
          </div>
          <svg className="patch-cables" aria-hidden="true">
            {outputGroups.flatMap(group => {
              const { id } = group[0];
              const sources = [...new Set(group
                .filter(channel => rackRoute(channel.id) === 0)
                .map(channel => inputGroupByChannel.get(channel.source)))];
              return sources.filter(source => source !== undefined).map(source =>
                <PatchCable key={`${source}:${id}`} input={source}
                  start={positions[`in-${source}`]} end={positions[`out-${id}`]} horizontal={horizontal} />);
            })}
            {drag && <PatchCable preview input={drag.input} start={positions[`in-${drag.input}`]}
              end={drag.point} horizontal={horizontal} />}
          </svg>
          <div className="patch-bank output-jacks" data-patch-bank>
            {outputGroups.map(group => {
              const { id } = group[0];
              const label = channelPairLabel(group);
              const mute = group.every(channel => channel.mute);
              const editable = group.every(channel => channel.source !== undefined);
              const sourceGroup = inputGroupByChannel.get(group[0].source);
              const source = group.every(channel => rackRoute(channel.id) === 0 && inputGroupByChannel.get(channel.source) === sourceGroup)
                ? sourceGroup : undefined;
              const effectsActive = group.some(channel => usesEffects(channel.id));
              const connected = effectsActive || group.some(channel => rackRoute(channel.id) === 0 && channel.source);
              const routeLabel = group.map((channel, side) =>
                `${group.length > 1 ? `${stereoSide(side)}: ` : ''}${usesEffects(channel.id) ? 'Effects' :
                  rackRoute(channel.id) === 0 && channel.source ? `input ${channel.source}` : 'disconnected'}`).join(', ');
              return (
                <div className="patch-output" key={id}>
                  <PatchJack label={`OUT ${label}${effectsActive ? ' · FX' : ''}`} color={inputColor(source)} data-output-jack={id}
                    data-patch-point={`out-${id}`}
                    aria-label={`Output jack ${label}, ${routeLabel}`} title={routeLabel}
                    disabled={!editable} onClick={() => connect(group, selected)} />
                  <div className="patch-output-controls">
                    <HardwarePorts channels={group} direction="output" ports={playbackPorts} change={change}
                      disabled={channel => !channel.mute} />
                    <div className="patch-output-actions">
                      <button type="button" className="mixer-button"
                        aria-label={`Mute output ${label}`} aria-pressed={mute}
                        onClick={() => group.forEach(channel => change(channel.id, 'mute', !mute))}>M</button>
                      <RackIconButton className="mixer-button patch-disconnect" label={`Disconnect output ${label}`}
                        path={unplugIconPath}
                        disabled={!connected || (effectsActive && rackBusy)}
                        onClick={() => disconnect(group)} />
                    </div>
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
