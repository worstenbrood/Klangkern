import React, { useEffect, useRef, useState } from 'react';
import { RackCables, RackJack } from './RackPatchCables.jsx';
import { RackIconButton } from './RackIconButton.jsx';
import { populatedSlots, replaceSlot } from './rackSlots.js';
import './patchbay.css';
import './effect-rack.css';

const sourceBit = source => 1 << (source - 1);

export function EffectsPatchbay({ rack, plugins, inputs, outputs, save, busy, change }) {
  const [selected, setSelected] = useState(null);
  const [selectedCable, setSelectedCable] = useState(null);
  const panel = useRef(null);
  useEffect(() => { setSelected(null); setSelectedCable(null); }, [rack.revision]);
  const inputCapacity = rack.routes.length;
  const sourceCapacity = inputCapacity + rack.slots.length;
  const disconnected = sourceCapacity + 1;
  const populated = populatedSlots(rack, plugins);
  const setSlot = (index, value) => save(replaceSlot(rack, index, value));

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
            const enabled = route !== disconnected;
            return <div key={id}>
              <span>OUT {id}</span>
              <RackJack port={`o${id}`} label={`Output ${id} destination jack`} disabled={busy || !mute}
                connect={() => connectSource(selected, `o${id}`)} />
              <div className="rack-output-actions">
                <button type="button" className="mixer-button" aria-label={`Mute channel ${id}`} aria-pressed={mute}
                  onClick={() => change(id, 'mute', !mute)}>M</button>
                <button type="button" className="mixer-button" aria-label={`Enable output ${id} routing`}
                  aria-pressed={enabled} disabled={busy || !mute} onClick={() => routeOutput(id, enabled ? disconnected : 0)}>
                  {enabled ? 'O' : 'X'}
                </button>
              </div>
            </div>;
          })}
        </div>
      </div>
    </section>
  );
}
