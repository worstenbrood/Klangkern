import React, { useEffect, useRef, useState } from 'react';
import './effect-rack.css';

const slotsPerRack = 8;
const disconnected = slotsPerRack * 2 + 1;
const emptySlot = { kind: 0, source: 0, bypass: false, parameter: 0 };
const internalEffects = {
  1: { name: 'Saturation', parameter: 'Drive', initial: 3 },
  2: { name: 'Trim', parameter: 'Gain', initial: 5 },
};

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

function Cables({ panel, links }) {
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

  return <svg className="rack-cables" aria-hidden="true">
    {links.map(({ from, to, fallback }) => {
      const start = positions[from];
      const end = positions[to];
      if (!start || !end) return null;
      const bend = Math.max(26, Math.abs(end[1] - start[1]) * 0.4);
      return <path key={to} strokeDasharray={fallback ? '4 5' : undefined}
        d={`M${start.join(',')} C${start[0]},${start[1] + bend} ${end[0]},${end[1] - bend} ${end.join(',')}`} />;
    })}
  </svg>;
}

function EffectParameter({ id, slot, effect, disabled, update }) {
  const trim = slot.kind === 2;
  const scale = trim ? 5 : 1;
  const value = Number((slot.parameter / scale).toFixed(2));
  const [draft, setDraft] = useState(String(value));
  useEffect(() => setDraft(String(value)), [value]);

  return <label className="rack-parameter">
    {effect.parameter}
    <input type="number" aria-label={`${effect.parameter} effect ${id}`} min="0" max={10 / scale}
      step={trim ? 0.01 : 0.1} value={draft} disabled={disabled}
      onChange={event => setDraft(event.target.value)}
      onKeyDown={event => { if (event.key === 'Enter') event.currentTarget.blur(); }}
      onBlur={() => {
        const next = Number(draft);
        if (!draft || !Number.isFinite(next) || next < 0 || next > 10 / scale) setDraft(String(value));
        else if (next !== value) update({ ...slot, parameter: next * scale });
      }} />
  </label>;
}

export function EffectRackPanel({ rack, patch, inputs, outputs, save, busy, change }) {
  const [selected, setSelected] = useState(null);
  const panel = useRef(null);
  useEffect(() => setSelected(null), [patch, rack.revision]);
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
      pick={() => setSelected(current => current === source ? null : source)} />;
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
          <EffectParameter id={index + 1} slot={slot} effect={internalEffects[slot.kind]} disabled={busy}
            update={value => setSlot(index, value)} />
          <button type="button" className="mixer-button" disabled={busy} aria-pressed={slot.bypass}
            onClick={() => setSlot(index, { ...slot, bypass: !slot.bypass })}>Bypass</button>
          <button type="button" className="mixer-button" disabled={busy}
            onClick={() => remove(index)}>Remove</button>
        </article>
      ))}
    </section>
  );

  const links = [];
  function link(source, to, fallback = false) {
    if (source && source !== disconnected) links.push({ from: `s${source}`, to, fallback });
  }
  populated.forEach(({ slot, index }) => link(slot.source, `e${index + 1}`));
  outputs.forEach(output => link(rack.routes[output.id - 1] || output.source,
    `o${output.id}`, rack.routes[output.id - 1] === 0));

  return (
    <section aria-label="Effects patchbay">
      <p className="rack-patch-help">Drag between jacks or select a source jack and then a destination. Mute affected outputs before repatching.</p>
      <div className="rack-patch" ref={panel} onKeyDown={event => {
        if (event.key === 'Escape') setSelected(null);
      }}>
        <Cables panel={panel} links={links} />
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
            <button type="button" className="mixer-button rack-unplug" disabled={busy || !slot.source}
              aria-label={`Unplug effect ${index + 1} IN`} title="Unplug IN"
              onClick={() => setSlot(index, { ...slot, source: 0 })}>
              <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor"
                strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                <path d="M7 3v4m4-4v4M5 7h8v2a4 4 0 0 1-8 0zm4 6v8m6-4 5 5m0-5-5 5" />
              </svg>
            </button>
          </div>
        ))}
        <div className="rack-patch-row rack-io-row">
          {outputs.map(({ id, mute }) => {
            const route = rack.routes[id - 1];
            const routeTo = source => save({ ...rack, routes: rack.routes.map((value, i) => i === id - 1 ? source : value) });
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
