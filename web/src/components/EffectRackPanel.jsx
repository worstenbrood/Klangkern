import React, { useMemo } from 'react';
import { PluginParameter } from './PluginParameter.jsx';
import { EffectEnabled } from './EffectEnabled.jsx';
import { RackIconButton } from './RackIconButton.jsx';
import { disconnectedRoute, populatedSlots, replaceSlot, sourceBit } from './rackSlots.js';
import './effect-rack.css';

const emptySlot = { kind: 0, sources: 0, bypass: false, parameters: [] };
const dryWet = { name: 'Dry/Wet', type: 'float', min: 0, max: 1, step: 0.01, default: 1, unit: '%' };

export function EffectRackPanel({ rack, plugins, vst3AvailableKinds, vst3UnavailableSlots, save, busy, effectType, setEffectType }) {
  const firstFree = rack.slots.findIndex(slot => !slot.kind);
  const inputCapacity = rack.routes.length;
  const disconnected = disconnectedRoute(rack);
  const populated = useMemo(() => populatedSlots(rack, plugins), [rack, plugins]);
  const effectChoices = useMemo(() => plugins.filter(plugin => plugin.format === effectType), [plugins, effectType]);
  const setSlot = (index, value) => save(replaceSlot(rack, index, value));

  function hasFreeWorker(kind) {
    const available = vst3AvailableKinds.filter(value => value === kind).length;
    const used = populated.filter(({ slot, index }) => slot.kind === kind && !vst3UnavailableSlots.includes(index + 1)).length;
    return available > used;
  }

  function remove(index) {
    const source = inputCapacity + 1 + index;
    save({
      ...rack,
      slots: rack.slots.map((slot, i) => i === index ? emptySlot : { ...slot, sources: slot.sources & ~sourceBit(source) }),
      routes: rack.routes.map(route => route === source ? disconnected : route),
    });
  }

  return (
    <section className="effects-rack" aria-label="Effects rack">
      <div className="rack-add">
        <select aria-label="Effect type" value={effectType} onChange={event => setEffectType(event.target.value)}>
          <option value="internal">Internal</option>
          <option value="vst3">VST3</option>
        </select>
        <select aria-label="Add effect" value="" disabled={busy || firstFree < 0} onChange={event => {
          const kind = Number(event.target.value);
          const parameters = effectChoices.find(plugin => plugin.kind === kind).parameters.map(parameter => parameter.default);
          setSlot(firstFree, { ...emptySlot, kind, parameters });
        }}>
          <option value="" disabled>{firstFree < 0 ? 'Rack full'
            : effectChoices.length ? 'Add effect' : 'No VST3 effects available'}</option>
          {effectChoices.map(plugin => <option key={plugin.id} value={plugin.kind}
            disabled={effectType === 'vst3' && !hasFreeWorker(plugin.kind)}>{plugin.name}</option>)}
        </select>
      </div>
      {populated.map(({ slot, index, plugin }) => (
        <article className="effect-unit" data-effect-enabled={!slot.bypass} key={`${index}:${slot.kind}`}>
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
            {slot.wet != null && <PluginParameter accessibleLabel={`Dry/Wet effect ${index + 1}`}
              parameter={dryWet} value={slot.wet} disabled={busy}
              update={wet => setSlot(index, { ...slot, wet })} />}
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
}
