import React, { useEffect, useRef, useState } from 'react';
import { PluginParameter } from './PluginParameter.jsx';
import { EffectEnabled } from './EffectEnabled.jsx';
import { RackCables, RackJack } from './RackPatchCables.jsx';
import './effect-rack.css';

const emptySlot = { kind: 0, sources: 0, bypass: false, parameters: [] };
const sourceBit = source => 1 << (source - 1);

function RackIconButton({ label, path, ...props }) {
  return <button type="button" className="mixer-button rack-icon" aria-label={label} title={label} {...props}>
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor"
      strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d={path} />
    </svg>
  </button>;
}

export function EffectRackPanel({ rack, plugins, vst3AvailableKinds, vst3UnavailableSlots, patch, inputs, outputs, save, busy, change }) {
  const [selected, setSelected] = useState(null);
  const [selectedCable, setSelectedCable] = useState(null);
  const [effectType, setEffectType] = useState('internal');
  const panel = useRef(null);
  useEffect(() => { setSelected(null); setSelectedCable(null); }, [patch, rack.revision]);
  const firstFree = rack.slots.findIndex(slot => !slot.kind);
  const inputCapacity = rack.routes.length;
  const sourceCapacity = inputCapacity + rack.slots.length;
  const disconnected = sourceCapacity + 1;
  const definitions = new Map(plugins.map(plugin => [plugin.kind, plugin]));
  const populated = rack.slots.flatMap((slot, index) => {
    if (!slot.kind) return [];
    const plugin = definitions.get(slot.kind);
    return [{
      slot, index, plugin,
      inputName: plugin?.inputs?.[0]?.name || 'IN',
      outputName: plugin?.outputs?.[0]?.name || 'OUT',
    }];
  });
  const effectChoices = plugins.filter(plugin => plugin.format === effectType);

  function hasFreeWorker(kind) {
    const available = vst3AvailableKinds.filter(value => value === kind).length;
    const used = populated.filter(({ slot, index }) => slot.kind === kind && !vst3UnavailableSlots.includes(index + 1)).length;
    return available > used;
  }

  function setSlot(index, value) {
    save({ ...rack, slots: rack.slots.map((slot, i) => i === index ? value : slot) });
  }

  function remove(index) {
    const source = inputCapacity + 1 + index;
    save({
      ...rack,
      slots: rack.slots.map((slot, i) => i === index ? emptySlot : { ...slot, sources: slot.sources & ~sourceBit(source) }),
      routes: rack.routes.map(route => route === source ? disconnected : route),
    });
  }

  function selectJack(source, label) {
    return <RackJack port={`s${source}`} label={label} disabled={busy} selected={selected === source}
      patchTo={port => connectSource(source, port)}
      pick={() => {
        setSelectedCable(null);
        setSelected(current => current === source ? null : source);
      }} />;
  }

  function routeOutput(id, source) {
    save({ ...rack, routes: rack.routes.map((value, i) => i === id - 1 ? source : value) });
  }

  function connectSource(source, port) {
    if (source == null || busy) return;
    const id = Number(port.slice(1));
    if (port.startsWith('e')) {
      const slot = rack.slots[id - 1];
      if (!slot?.kind || source === inputCapacity + id || (slot.sources & sourceBit(source))) return;
      setSlot(id - 1, { ...slot, sources: slot.sources | sourceBit(source) });
    } else if (port.startsWith('o') && outputs.some(output => output.id === id && output.mute)) {
      routeOutput(id, source);
    }
  }

  if (!patch) return (
    <section className="effects-rack" aria-label="Effects rack">
      <div className="rack-add">
        <select aria-label="Effect type" value={effectType} onChange={event => setEffectType(event.target.value)}>
          <option value="internal">Internal</option>
          <option value="vst3">VST3</option>
        </select>
        <select aria-label="Add effect" value="" disabled={busy || firstFree < 0} onChange={event => {
          const kind = Number(event.target.value);
          const parameters = definitions.get(kind).parameters.map(parameter => parameter.default);
          setSlot(firstFree, { ...emptySlot, kind, parameters });
        }}>
          <option value="" disabled>{firstFree < 0 ? 'Rack full'
            : effectChoices.length ? 'Add effect' : 'No VST3 effects available'}</option>
          {effectChoices.map(plugin => <option key={plugin.id} value={plugin.kind}
            disabled={effectType === 'vst3' && !hasFreeWorker(plugin.kind)}>{plugin.name}</option>)}
        </select>
      </div>
      {populated.map(({ slot, index, plugin }) => (
        <article className="effect-unit" key={`${index}:${slot.kind}`}>
          <div className="rack-effect-heading">
            <EffectEnabled label={`Enable effect ${index + 1}`} checked={!slot.bypass} disabled={busy}
              onChange={checked => setSlot(index, { ...slot, bypass: !checked })} />
            <div>
              <h2>{plugin?.name ?? 'Unknown effect'} {index + 1}</h2>
              {plugin?.format !== 'internal' && vst3UnavailableSlots.includes(index + 1)
                && <small>Plugin unavailable</small>}
            </div>
          </div>
          <div className="rack-parameters">
            {plugin?.parameters.map((parameter, parameterIndex) => (
              <PluginParameter key={parameter.id} accessibleLabel={`${parameter.name} effect ${index + 1}`}
                parameter={parameter} disabled={busy}
                value={slot.parameters[parameterIndex]} update={value => setSlot(index, {
                  ...slot,
                  parameters: slot.parameters.map((current, position) => position === parameterIndex ? value : current),
                })} />
            ))}
          </div>
          <div className="rack-effect-actions">
            <RackIconButton label={`Remove effect ${index + 1}`} disabled={busy}
              path="M3 6h18m-2 0-1 14H6L5 6m4 0V3h6v3m-5 4v6m4-6v6" onClick={() => remove(index)} />
          </div>
        </article>
      ))}
    </section>
  );

  const links = [];
  const portNames = new Map([
    ...inputs.map(({ id }) => [`s${id}`, `IN ${id}`]),
    ...outputs.map(({ id }) => [`o${id}`, `OUT ${id}`]),
    ...populated.flatMap(({ index, inputName, outputName }) => [
      [`e${index + 1}`, `effect ${index + 1} ${inputName}`],
      [`s${inputCapacity + 1 + index}`, `effect ${index + 1} ${outputName}`],
    ]),
  ]);
  function link(source, to, disconnect, fallback = false) {
    const from = `s${source}`;
    if (portNames.has(from) && portNames.has(to)) {
      links.push({ from, to, disconnect, fallback, label: `Cable from ${portNames.get(from)} to ${portNames.get(to)}` });
    }
  }
  populated.forEach(({ slot, index }) => {
    for (let source = 1; source <= sourceCapacity; source += 1) {
      const bit = sourceBit(source);
      if (slot.sources & bit) link(source, `e${index + 1}`,
        () => setSlot(index, { ...slot, sources: slot.sources & ~bit }));
    }
  });
  outputs.forEach(output => link(rack.routes[output.id - 1] || output.source,
    `o${output.id}`, () => routeOutput(output.id, disconnected), rack.routes[output.id - 1] === 0));

  return (
    <section aria-label="Effects patchbay">
      <p className="rack-patch-help">Connect a source jack or an effect OUT to any effect IN or mixer OUT. Drag between jacks or click the source, then the destination. Double-click a cable to unplug it. Mute affected outputs before repatching.</p>
      <div className="rack-patch" ref={panel} onKeyDown={event => {
        if (event.key === 'Escape') { setSelected(null); setSelectedCable(null); }
      }}>
        <RackCables panel={panel} links={links} selected={selectedCable} busy={busy}
          select={cable => { setSelected(null); setSelectedCable(cable); }} />
        <div className="rack-patch-row rack-io-row" data-patch-bank>
          {inputs.map(({ id }) => <div key={id}><span>IN {id}</span>{selectJack(id, `Input ${id} source jack`)}</div>)}
        </div>
        {populated.map(({ slot, index, plugin, inputName, outputName }) => {
          return <div className="rack-patch-row rack-effect-row" data-patch-bank key={index}>
            <strong>{plugin?.name ?? 'Unknown effect'} {index + 1}</strong>
            <div className="rack-effect-port">
              <RackJack port={`e${index + 1}`} label={`Effect ${index + 1} ${inputName} jack`} disabled={busy}
                connect={() => connectSource(selected, `e${index + 1}`)} />
              <span>{inputName}</span>
            </div>
            <div className="rack-effect-port">
              {selectJack(inputCapacity + 1 + index, `Effect ${index + 1} ${outputName} jack`)}
              <span>{outputName}</span>
            </div>
            <RackIconButton label={`Unplug all cables from effect ${index + 1} ${inputName}`} disabled={busy || !slot.sources}
              path="M7 3v4m4-4v4M5 7h8v2a4 4 0 0 1-8 0zm4 6v8m6-4 5 5m0-5-5 5"
              onClick={() => setSlot(index, { ...slot, sources: 0 })} />
          </div>;
        })}
        <div className="rack-patch-row rack-io-row" data-patch-bank>
          {outputs.map(({ id, mute }) => {
            const route = rack.routes[id - 1];
            const routeTo = source => routeOutput(id, source);
            return <div key={id}>
              <RackJack port={`o${id}`} label={`Output ${id} destination jack`} disabled={busy || !mute}
                connect={() => connectSource(selected, `o${id}`)} />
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
