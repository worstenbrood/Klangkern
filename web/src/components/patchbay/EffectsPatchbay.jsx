import React, { useEffect, useRef, useState } from 'react';
import { channelPairLabel, groupMixerChannels } from '../../audio/mixerChannels.js';
import { RackCables, RackJack } from './RackPatchCables.jsx';
import { effectColor, inputColor } from './patchbayColors.js';
import { useEffectReorder } from '../effects/EffectReorder.jsx';
import { RackIconButton, unplugIconPath } from '../effects/RackIconButton.jsx';
import { disconnectedRoute, leftSource, populatedSlots, replaceSlot, rightSource, sourceBit, stacksEffectControls } from '../effects/rackSlots.js';
import './patchbay.css';
import '../effects/effect-rack.css';

const groupPorts = (ports, stereo) => stereo ? [ports] : ports.map(port => [port]);
const portLabel = group => {
  const name = group[0].name;
  return group.length === 2 ? name.replace(/ [LR]$/, ' L/R') : name;
};
export function EffectsPatchbay({ rack, plugins, inputs, outputs, save, busy, change, stereoMixer, hiddenEffectKinds }) {
  const [selected, setSelected] = useState(null);
  const [selectedCable, setSelectedCable] = useState(null);
  const panel = useRef(null);
  useEffect(() => { setSelected(null); setSelectedCable(null); }, [rack.revision, stereoMixer]);
  const disconnected = disconnectedRoute(rack);
  const lastSource = rightSource(rack, rack.slots.length - 1);
  const populated = populatedSlots(rack, plugins, hiddenEffectKinds).map(effect => ({
    ...effect,
    color: effectColor(effect.index, effect.slot),
  }));
  const inputGroups = groupMixerChannels(inputs, stereoMixer);
  const outputGroups = groupMixerChannels(outputs, stereoMixer);
  const { groupProps, controls } = useEffectReorder(rack, populated, save, busy);
  const sourceColors = new Map([
    ...inputs.map(({ id }) => [id, inputColor(id)]),
    ...populated.flatMap(({ color, outputPorts }) => outputPorts.map(({ source }) => [source, color])),
  ]);
  const setSlot = (index, value) => save(replaceSlot(rack, index, value));
  const destinations = new Map(populated.flatMap(({ index, slot, inputPorts }) =>
    inputPorts.map(input => [input.port, { index, slot, input, stereo: inputPorts.length === 2 }])));

  const sourceGroups = [
    ...inputGroups.map(group => ({ ids: group.map(({ id }) => id), name: `IN ${channelPairLabel(group)}` })),
    ...populated.flatMap(({ index, outputPorts }) => groupPorts(outputPorts, stereoMixer)
      .map(group => ({ ids: group.map(({ source }) => source), name: `effect ${index + 1} ${portLabel(group)}` }))),
  ];
  const destinationGroups = [
    ...outputGroups.map(group => ({ ports: group.map(({ id }) => `o${id}`), name: `OUT ${channelPairLabel(group)}` })),
    ...populated.flatMap(({ index, inputPorts }) => groupPorts(inputPorts, stereoMixer)
      .map(group => ({ ports: group.map(({ port }) => port), name: `effect ${index + 1} ${portLabel(group)}` }))),
  ];
  const sourceGroupById = new Map(sourceGroups.flatMap(group => group.ids.map(id => [id, group])));
  const destinationGroupByPort = new Map(destinationGroups.flatMap(group => group.ports.map(port => [port, group])));

  function routeOutputs(group, source) {
    const ids = new Set(group.map(({ id }) => id));
    save({ ...rack, routes: rack.routes.map((value, i) => ids.has(i + 1) ? source : value) });
  }

  function updateConnections(connections, connected) {
    const slots = [...rack.slots];
    const routes = [...rack.routes];
    let changed = false;
    for (const { source, port } of connections) {
      const target = destinations.get(port);
      if (target) {
        const { index, input, stereo } = target;
        if (source === leftSource(rack, index) || source === rightSource(rack, index)) return;
        const slot = slots[index];
        const before = slot[input.field] ?? slot.sources;
        const bit = sourceBit(source);
        const after = connected ? before | bit : before & ~bit;
        if (before === after) continue;
        slots[index] = {
          ...slot,
          rightSources: stereo ? slot.rightSources ?? slot.sources : slot.rightSources,
          [input.field]: after,
        };
      } else {
        const index = Number(port.slice(1)) - 1;
        const after = connected ? source : disconnected;
        if (routes[index] === after) continue;
        routes[index] = after;
      }
      changed = true;
    }
    if (changed) save({ ...rack, slots, routes });
  }

  function connectSource(source, port) {
    if (source == null || busy) return;
    const from = sourceGroupById.get(source);
    const to = destinationGroupByPort.get(port);
    if (!from || !to) return;
    if (to.ports.length === 1 && from.ids.length > 1) {
      // Only an effect input can sum several sources into one jack.
      if (destinations.has(port)) updateConnections(from.ids.map(id => ({ source: id, port })), true);
      return;
    }
    updateConnections(to.ports.map((target, side) => ({ source: from.ids[side] ?? from.ids[0], port: target })), true);
  }

  function selectJack(source, label) {
    return <RackJack port={`s${source}`} label={label} color={sourceColors.get(source)} disabled={busy} selected={selected === source}
      patchTo={port => connectSource(source, port)}
      pick={() => {
        setSelectedCable(null);
        setSelected(current => current === source ? null : source);
      }} />;
  }

  const links = new Map();
  function link(source, port, fallback = false) {
    const sourceGroup = sourceGroupById.get(source);
    const destinationGroup = destinationGroupByPort.get(port);
    if (!sourceGroup || !destinationGroup) return;
    const from = `s${sourceGroup.ids[0]}`;
    const to = destinationGroup.ports[0];
    const key = `${from}:${to}`;
    const existing = links.get(key);
    if (existing) {
      existing.connections.push({ source, port });
      existing.fallback &&= fallback;
      return;
    }
    const connections = [{ source, port }];
    links.set(key, {
      from, to, connections, fallback, color: sourceColors.get(sourceGroup.ids[0]),
      label: `Cable from ${sourceGroup.name} to ${destinationGroup.name}`,
      disconnect: () => updateConnections(connections, false),
    });
  }
  destinations.forEach(({ input }, port) => {
    for (let source = 1; source <= lastSource; source += 1) {
      if (source !== disconnected && (input.sources & sourceBit(source))) link(source, port);
    }
  });
  outputs.forEach(output => link(rack.routes[output.id - 1] || output.source,
    `o${output.id}`, rack.routes[output.id - 1] === 0));

  return (
    <section aria-label="Effects patchbay">
      <div className="rack-patch" ref={panel} {...groupProps} onKeyDown={event => {
        if (event.key === 'Escape') { setSelected(null); setSelectedCable(null); }
      }}>
        <RackCables panel={panel} links={[...links.values()]} selected={selectedCable} busy={busy} revision={rack.revision}
          select={cable => { setSelected(null); setSelectedCable(cable); }} />
        <div className="rack-patch-row rack-io-row rack-input-row" data-stereo={stereoMixer || undefined} data-patch-bank>
          {inputGroups.map(group => (
            <div className="rack-io-group" key={group[0].id}>
              <div>
                <span>IN {channelPairLabel(group)}</span>
                {selectJack(group[0].id, `Input ${channelPairLabel(group)} source jack`)}
              </div>
            </div>
          ))}
        </div>
        {populated.map(({ slot, index, plugin, inputPorts, outputPorts, color }, position) => {
          const rowProps = controls(position);
          const inputBuses = groupPorts(inputPorts, stereoMixer);
          const outputBuses = groupPorts(outputPorts, stereoMixer);
          return <div className="rack-patch-row rack-effect-row" data-patch-bank data-effect-enabled={!slot.bypass} {...rowProps}
            style={{ '--rack-effect-color': color }} data-stacked-controls={stacksEffectControls(slot, plugin) ? '' : undefined} key={index}>
            <strong>{plugin?.name ?? 'Unknown effect'} {index + 1}</strong>
            <div className="rack-effect-ports">
              {inputBuses.map(group => {
                const { port } = group[0];
                return (
                  <div className="rack-effect-port" key={port}>
                    <RackJack port={port} color={color} label={`Effect ${index + 1} ${portLabel(group)} jack`} disabled={busy}
                      connect={() => connectSource(selected, port)} />
                    <span>{portLabel(group)}</span>
                  </div>
                );
              })}
            </div>
            <div className="rack-effect-ports">
              {outputBuses.map(group => {
                const { source } = group[0];
                return (
                  <div className="rack-effect-port" key={source}>
                    {selectJack(source, `Effect ${index + 1} ${portLabel(group)} jack`)}
                    <span>{portLabel(group)}</span>
                  </div>
                );
              })}
            </div>
            <div className="rack-effect-actions">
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
          {outputGroups.map(group => {
            const { id } = group[0];
            const label = channelPairLabel(group);
            const enabled = group.some(member => rack.routes[member.id - 1] !== disconnected);
            const mute = group.every(member => member.mute);
            return <div className="rack-io-group" key={id}>
              <div>
                <span>OUT {label}</span>
                <RackJack port={`o${id}`} label={`Output ${label} destination jack`} disabled={busy}
                  connect={() => connectSource(selected, `o${id}`)} />
                <div className="rack-output-actions">
                  <button type="button" className="mixer-button" aria-label={`Mute channel ${label}`} aria-pressed={mute}
                    onClick={() => group.forEach(member => change(member.id, 'mute', !mute))}>M</button>
                  <RackIconButton label={`Enable output ${label} routing`} path={unplugIconPath}
                    title={enabled ? `Disconnect output ${label}` : `Restore mixer routing for output ${label}`}
                    aria-pressed={enabled} disabled={busy} onClick={() => routeOutputs(group, enabled ? disconnected : 0)} />
                </div>
              </div>
            </div>;
          })}
        </div>
      </div>
    </section>
  );
}
