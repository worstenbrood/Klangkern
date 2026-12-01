import React, { useEffect, useRef, useState } from 'react';
import { groupMixerChannels } from '../mixerChannels.js';
import { RackCables, RackJack } from './RackPatchCables.jsx';
import { effectColor, inputColor } from './patchbayColors.js';
import { useEffectReorder } from './EffectReorder.jsx';
import { RackIconButton, unplugIconPath } from './RackIconButton.jsx';
import { disconnectedRoute, leftSource, populatedSlots, replaceSlot, rightSource, sourceBit } from './rackSlots.js';
import './patchbay.css';
import './effect-rack.css';


export function EffectsPatchbay({ rack, plugins, inputs, outputs, save, busy, change, stereoMixer }) {
  const [selected, setSelected] = useState(null);
  const [selectedCable, setSelectedCable] = useState(null);
  const panel = useRef(null);
  useEffect(() => { setSelected(null); setSelectedCable(null); }, [rack.revision]);
  const disconnected = disconnectedRoute(rack);
  const lastSource = rightSource(rack, rack.slots.length - 1);
  const populated = populatedSlots(rack, plugins).map(effect => ({
    ...effect,
    color: effectColor(effect.index, effect.slot),
  }));
  const { groupProps, controls } = useEffectReorder(rack, populated, save, busy);
  const sourceColors = new Map([
    ...inputs.map(({ id }) => [id, inputColor(id)]),
    ...populated.flatMap(({ color, outputPorts }) => outputPorts.map(({ source }) => [source, color])),
  ]);
  const setSlot = (index, value) => save(replaceSlot(rack, index, value));
  const destinations = new Map(populated.flatMap(({ index, slot, inputPorts }) =>
    inputPorts.map(input => [input.port, { index, slot, input, stereo: inputPorts.length === 2 }])));

  function setInputSources(port, sources) {
    const { index, slot, input, stereo } = destinations.get(port);
    setSlot(index, {
      ...slot,
      rightSources: stereo ? slot.rightSources ?? slot.sources : slot.rightSources,
      [input.field]: sources,
    });
  }

  function selectJack(source, label) {
    return <RackJack port={`s${source}`} label={label} color={sourceColors.get(source)} disabled={busy} selected={selected === source}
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
    const target = destinations.get(port);
    const bit = sourceBit(source);
    if (target) {
      const { index, input } = target;
      if (source === leftSource(rack, index) || source === rightSource(rack, index) || (input.sources & bit)) return;
      setInputSources(port, input.sources | bit);
      return;
    }
    const id = Number(port.slice(1));
    if (port.startsWith('o') && outputs.some(output => output.id === id)) {
      routeOutput(id, source);
    }
  }

  const links = [];
  const portNames = new Map([
    ...inputs.map(({ id }) => [`s${id}`, `IN ${id}`]),
    ...outputs.map(({ id }) => [`o${id}`, `OUT ${id}`]),
    ...populated.flatMap(({ index, inputPorts, outputPorts }) => [
      ...inputPorts.map(({ port, name }) => [port, `effect ${index + 1} ${name}`]),
      ...outputPorts.map(({ source, name }) => [`s${source}`, `effect ${index + 1} ${name}`]),
    ]),
  ]);
  function link(source, to, disconnect, fallback = false) {
    const from = `s${source}`;
    if (portNames.has(from) && portNames.has(to)) {
      links.push({ from, to, disconnect, fallback, color: sourceColors.get(source), label: `Cable from ${portNames.get(from)} to ${portNames.get(to)}` });
    }
  }
  destinations.forEach(({ input }, port) => {
    for (let source = 1; source <= lastSource; source += 1) {
      if (source === disconnected) continue;
      const bit = sourceBit(source);
      if (input.sources & bit) link(source, port, () => setInputSources(port, input.sources & ~bit));
    }
  });
  outputs.forEach(output => link(rack.routes[output.id - 1] || output.source,
    `o${output.id}`, () => routeOutput(output.id, disconnected), rack.routes[output.id - 1] === 0));

  return (
    <section aria-label="Effects patchbay">
      <div className="rack-patch" ref={panel} {...groupProps} onKeyDown={event => {
        if (event.key === 'Escape') { setSelected(null); setSelectedCable(null); }
      }}>
        <RackCables panel={panel} links={links} selected={selectedCable} busy={busy}
          select={cable => { setSelected(null); setSelectedCable(cable); }} />
        <div className="rack-patch-row rack-io-row rack-input-row" data-stereo={stereoMixer || undefined} data-patch-bank>
          {groupMixerChannels(inputs, stereoMixer).map(group => (
            <div className="rack-io-group" key={group[0].id}>
              {group.map(({ id }) => <div key={id}><span>IN {id}</span>{selectJack(id, `Input ${id} source jack`)}</div>)}
            </div>
          ))}
        </div>
        {populated.map(({ slot, index, plugin, inputPorts, outputPorts, color }, position) => {
          const { rowProps, buttons } = controls(position);
          const controlCount = (plugin?.parameters.length ?? 0) + Number(slot.wet != null);
          return <div className="rack-patch-row rack-effect-row" data-patch-bank data-effect-enabled={!slot.bypass} {...rowProps}
            style={{ '--rack-effect-color': color }} data-stacked-controls={controlCount >= 3 ? '' : undefined} key={index}>
            <strong>{plugin?.name ?? 'Unknown effect'} {index + 1}</strong>
            <div className="rack-effect-ports">
              {inputPorts.map(({ port, name }, channel) => (
                <div className="rack-effect-port" key={port}>
                  <RackJack port={port} color={color} label={`Effect ${index + 1} ${name} jack`} disabled={busy}
                    connect={() => connectSource(selected, port)} />
                  <span>{outputPorts[channel]?.name ?? name}</span>
                </div>
              ))}
            </div>
            <div className="rack-effect-ports">
              {outputPorts.map(({ source, name }, channel) => (
                <div className="rack-effect-port" key={source}>
                  {selectJack(source, `Effect ${index + 1} ${name} jack`)}
                  <span>{inputPorts[channel]?.name ?? name}</span>
                </div>
              ))}
            </div>
            <div className="rack-effect-actions">
              {buttons}
              <RackIconButton label={`Unplug all input cables from effect ${index + 1}`}
                disabled={busy || !inputPorts.some(input => input.sources)}
                path={unplugIconPath}
                onClick={() => setSlot(index, {
                  ...slot, sources: 0, rightSources: inputPorts.length === 2 ? 0 : slot.rightSources,
                })} />
            </div>
          </div>;
        })}
        <div className="rack-patch-row rack-io-row" data-stereo={stereoMixer || undefined} data-patch-bank>
          {groupMixerChannels(outputs, stereoMixer).map(group => (
            <div className="rack-io-group" key={group[0].id}>
              {group.map(({ id, mute }) => {
                const route = rack.routes[id - 1];
                const enabled = route !== disconnected;
                return <div key={id}>
                  <span>OUT {id}</span>
                  <RackJack port={`o${id}`} label={`Output ${id} destination jack`} disabled={busy}
                    connect={() => connectSource(selected, `o${id}`)} />
                  <div className="rack-output-actions">
                    <button type="button" className="mixer-button" aria-label={`Mute channel ${id}`} aria-pressed={mute}
                      onClick={() => change(id, 'mute', !mute)}>M</button>
                    <RackIconButton label={`Enable output ${id} routing`} path={unplugIconPath}
                      title={enabled ? `Disconnect output ${id}` : `Restore mixer routing for output ${id}`}
                      aria-pressed={enabled} disabled={busy} onClick={() => routeOutput(id, enabled ? disconnected : 0)} />
                  </div>
                </div>;
              })}
            </div>
          ))}
        </div>
      </div>
    </section>
  );
}
