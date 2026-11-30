import React, { useEffect, useRef, useState } from 'react';
import { GainKnob, RotaryKnob } from './GainKnob.jsx';
import './effect-rack.css';

const slotsPerRack = 8;
const disconnected = slotsPerRack * 2 + 1;
const emptySlot = { kind: 0, source: 0, bypass: false, parameter: 0 };
const driveSensitivity = { normal: 0.05, fine: 0.01 };
const trimScale = 5;
const internalEffects = {
  1: { name: 'Saturation', initial: 3 },
  2: { name: 'Trim', initial: trimScale },
};

function RackIconButton({ label, path, ...props }) {
  return <button type="button" className="mixer-button rack-icon" aria-label={label} title={label} {...props}>
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor"
      strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d={path} />
    </svg>
  </button>;
}

function Jack({ port, label, selected, disabled, pick, connect }) {
  return (
    <button type="button" className="patch-jack rack-jack" data-rack-port={port}
      aria-label={label} title={label} aria-pressed={pick ? selected : undefined} disabled={disabled}
      draggable={!!pick} onDragStart={pick && (event => {
        event.dataTransfer.setData('application/x-klangkern-jack', port);
        event.dataTransfer.effectAllowed = 'link';
        pick();
      })} onDragOver={connect && (event => event.preventDefault())}
      onDrop={connect && (event => {
        event.preventDefault();
        const from = event.dataTransfer.getData('application/x-klangkern-jack');
        if (from && event.currentTarget.closest('.rack-patch').querySelector(`[data-rack-port="s${Number(from.slice(1))}"]`))
          connect(Number(from.slice(1)));
      })} onClick={pick || (() => connect())} />
  );
}

function Cables({ panel, links, selected, select, busy }) {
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
      const bend = Math.max(26, Math.abs(end[1] - start[1]) * 0.4);
      const shape = `M${start.join(',')} C${start[0]},${start[1] + bend} ${end[0]},${end[1] - bend} ${end.join(',')}`;
      const source = Number(from.slice(1));
      const destination = Number(to.slice(1));
      const label = `Cable from ${source <= slotsPerRack ? `IN ${source}` : `effect ${source - slotsPerRack} OUT`} to ${to.startsWith('e') ? `effect ${destination} IN` : `OUT ${destination}`}`;
      return <g key={to} className="rack-cable" data-selected={selected === to}>
        <path className="rack-cable-line" d={shape} strokeDasharray={fallback ? '4 5' : undefined} aria-hidden="true" />
        <path className="rack-cable-target" d={shape} role="button" tabIndex={0} aria-label={label}
          aria-pressed={selected === to} onClick={() => select(to)} onDoubleClick={() => { if (!busy) disconnect(); }}
          onKeyDown={event => {
            if (['Enter', ' ', 'Delete'].includes(event.key)) event.preventDefault();
            if (event.key === 'Enter' || event.key === ' ') select(to);
            if (event.key === 'Delete' && !busy) disconnect();
          }}>
          <title>{label}</title>
        </path>
      </g>;
    })}
  </svg>;
}

function EffectParameter({ id, slot, disabled, update }) {
  const trim = slot.kind === 2;
  const scale = trim ? trimScale : 1;
  const value = Number((slot.parameter / scale).toFixed(2));
  const [draft, setDraft] = useState(value);
  useEffect(() => { if (!disabled) setDraft(value); }, [value, disabled]);
  const props = {
    value: draft, disabled, onChange: setDraft,
    onCommit: next => { if (next !== value) update({ ...slot, parameter: next * scale }); },
  };
  return <div className="rack-parameter">{trim
    ? <GainKnob {...props} accessibleLabel={`Gain effect ${id}`} />
    : <RotaryKnob {...props} label="Drive" accessibleLabel={`Drive effect ${id}`} min={0} max={10}
      step={0.1} reset={internalEffects[1].initial} dragSensitivity={driveSensitivity}
      displayValue={draft.toFixed(1)}
      resetHint="Drag up or down. Hold Shift for finer adjustment. Double-click to reset Drive." />}
  </div>;
}

export function EffectRackPanel({ rack, patch, inputs, outputs, save, busy, change }) {
  const [selected, setSelected] = useState(null);
  const [selectedCable, setSelectedCable] = useState(null);
  const panel = useRef(null);
  useEffect(() => { setSelected(null); setSelectedCable(null); }, [patch, rack.revision]);
  const firstFree = rack.slots.findIndex(slot => !slot.kind);
  const populated = rack.slots.flatMap((slot, index) => slot.kind ? [{ slot, index }] : []);

  function setSlot(index, value) {
    save({ ...rack, slots: rack.slots.map((slot, i) => i === index ? value : slot) });
  }

  function remove(index) {
    const source = slotsPerRack + 1 + index;
    save({
      ...rack,
      slots: rack.slots.map((slot, i) => i === index ? emptySlot : slot.source === source ? { ...slot, source: 0 } : slot),
      routes: rack.routes.map(route => route === source ? disconnected : route),
    });
  }

  function selectJack(source, label) {
    return <Jack port={`s${source}`} label={label} disabled={busy} selected={selected === source}
      pick={() => {
        setSelectedCable(null);
        setSelected(current => current === source ? null : source);
      }} />;
  }

  function routeOutput(id, source) {
    save({ ...rack, routes: rack.routes.map((value, i) => i === id - 1 ? source : value) });
  }

  if (!patch) return (
    <section className="effects-rack" aria-label="Effects rack">
      <label className="rack-add">
        Add effect
        <select value="" disabled={busy || firstFree < 0} onChange={event => {
          const kind = Number(event.target.value);
          setSlot(firstFree, { ...emptySlot, kind, parameter: internalEffects[kind].initial });
        }}>
          <option value="" disabled>{firstFree < 0 ? 'Rack full' : 'Choose effect'}</option>
          <optgroup label="Internal">
            {Object.entries(internalEffects).map(([kind, effect]) => <option key={kind} value={kind}>{effect.name}</option>)}
          </optgroup>
          <optgroup label="VST">
            <option disabled>ARM64 plugin host unavailable</option>
          </optgroup>
        </select>
      </label>
      {populated.map(({ slot, index }) => (
        <article className="effect-unit" key={index}>
          <h2>{internalEffects[slot.kind].name} {index + 1}</h2>
          <EffectParameter id={index + 1} slot={slot} disabled={busy}
            update={value => setSlot(index, value)} />
          <RackIconButton label={`Bypass effect ${index + 1}`} disabled={busy} aria-pressed={slot.bypass}
            path="M3 12h3l4 4h3m-7-4 4-4h11m-4-4 4 4-4 4m0 4h4"
            onClick={() => setSlot(index, { ...slot, bypass: !slot.bypass })} />
          <RackIconButton label={`Remove effect ${index + 1}`} disabled={busy}
            path="M3 6h18m-2 0-1 14H6L5 6m4 0V3h6v3m-5 4v6m4-6v6" onClick={() => remove(index)} />
        </article>
      ))}
    </section>
  );

  const links = [];
  function link(source, to, disconnect, fallback = false) {
    if (source && source !== disconnected) links.push({ from: `s${source}`, to, disconnect, fallback });
  }
  populated.forEach(({ slot, index }) => link(slot.source, `e${index + 1}`,
    () => setSlot(index, { ...slot, source: 0 })));
  outputs.forEach(output => link(rack.routes[output.id - 1] || output.source,
    `o${output.id}`, () => routeOutput(output.id, disconnected), rack.routes[output.id - 1] === 0));

  return (
    <section aria-label="Effects patchbay">
      <p className="rack-patch-help">Drag between jacks or click them in order. Click a cable to select it and double-click to unplug it. Mute affected outputs before repatching.</p>
      <div className="rack-patch" ref={panel} onKeyDown={event => {
        if (event.key === 'Escape') { setSelected(null); setSelectedCable(null); }
      }}>
        <Cables panel={panel} links={links} selected={selectedCable} busy={busy}
          select={cable => { setSelected(null); setSelectedCable(cable); }} />
        <div className="rack-patch-row rack-io-row">
          {inputs.map(({ id }) => <div key={id}><span>IN {id}</span>{selectJack(id, `Input ${id} source jack`)}</div>)}
        </div>
        {populated.map(({ slot, index }) => (
          <div className="rack-patch-row rack-effect-row" key={index}>
            <strong>{internalEffects[slot.kind].name} {index + 1}</strong>
            <div className="rack-effect-port">
              <Jack port={`e${index + 1}`} label={`Effect ${index + 1} IN jack`} disabled={busy}
                connect={(source = selected) => { if (source != null) setSlot(index, { ...slot, source }); }} />
              <span>IN</span>
            </div>
            <div className="rack-effect-port">
              {selectJack(slotsPerRack + 1 + index, `Effect ${index + 1} OUT jack`)}
              <span>OUT</span>
            </div>
            <RackIconButton label={`Unplug effect ${index + 1} IN`} disabled={busy || !slot.source}
              path="M7 3v4m4-4v4M5 7h8v2a4 4 0 0 1-8 0zm4 6v8m6-4 5 5m0-5-5 5"
              onClick={() => setSlot(index, { ...slot, source: 0 })} />
          </div>
        ))}
        <div className="rack-patch-row rack-io-row">
          {outputs.map(({ id, mute }) => {
            const route = rack.routes[id - 1];
            const routeTo = source => routeOutput(id, source);
            return <div key={id}>
              <Jack port={`o${id}`} label={`Output ${id} destination jack`} disabled={busy || !mute}
                connect={(source = selected) => { if (source != null) routeTo(source); }} />
              <span>OUT {id}</span>
              <button type="button" className="mixer-button" aria-pressed={mute} onClick={() => change(id, 'mute', !mute)}>Mute</button>
              <select aria-label={`Output ${id} routing`} value={route === 0 || route === disconnected ? route : ''}
                disabled={busy || !mute} onChange={event => routeTo(Number(event.target.value))}>
                <option value="" disabled>Rack</option>
                <option value="0">Mixer</option>
                <option value={disconnected}>Off</option>
              </select>
            </div>;
          })}
        </div>
      </div>
    </section>
  );
}
