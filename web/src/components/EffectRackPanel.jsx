import React, { useMemo } from 'react';
import { PluginParameter } from './PluginParameter.jsx';
import { useEffectReorder } from './EffectReorder.jsx';
import { EffectEnabled } from './EffectEnabled.jsx';
import { defaultEffectHue, effectColor } from './patchbayColors.js';
import { RackIconButton } from './RackIconButton.jsx';
import { disconnectedRoute, isStereoInput, leftSource, populatedSlots, replaceSlot, rightSource, sourceBit } from './rackSlots.js';
import './effect-rack.css';

const emptySlot = { kind: 0, sources: 0, bypass: false, parameters: [] };
const dryWet = { name: 'Dry/Wet', type: 'float', min: -1, max: 1, step: 0.05, default: 0, unit: '' };
const toWet = mix => (mix + 1) / 2;
const fromWet = wet => wet * 2 - 1;

export function EffectRackPanel({ rack, plugins, vst3AvailableKinds, vst3UnavailableSlots, save, busy, effectType, setEffectType }) {
  const firstFree = rack.slots.findIndex(slot => !slot.kind);
  const disconnected = disconnectedRoute(rack);
  const populated = useMemo(() => populatedSlots(rack, plugins), [rack, plugins]);
  const effectChoices = useMemo(() => plugins.filter(plugin => plugin.format === effectType), [plugins, effectType]);
  const setSlot = (index, value) => save(replaceSlot(rack, index, value));

  const { groupProps, controls } = useEffectReorder(rack, populated, save, busy);

  function hasFreeWorker(kind) {
    const available = vst3AvailableKinds.filter(value => value === kind).length;
    const used = populated.filter(({ slot, index }) => slot.kind === kind && !vst3UnavailableSlots.includes(index + 1)).length;
    return available > used;
  }

  function remove(index) {
    const left = leftSource(rack, index);
    const right = rightSource(rack, index);
    const mask = sourceBit(left) | sourceBit(right);
    save({
      ...rack,
      slots: rack.slots.map((slot, i) => i === index ? emptySlot : {
        ...slot,
        sources: slot.sources & ~mask,
        rightSources: slot.rightSources == null ? slot.rightSources : slot.rightSources & ~mask,
      }),
      routes: rack.routes.map(route => route === left || route === right ? disconnected : route),
    });
  }

  return (
    <section className="effects-rack" aria-label="Effects rack" {...groupProps}>
      <div className="rack-add">
        <select aria-label="Effect type" value={effectType} onChange={event => setEffectType(event.target.value)}>
          <option value="internal">Internal</option>
          <option value="vst3">VST3</option>
        </select>
        <select aria-label="Add effect" value="" disabled={busy || firstFree < 0} onChange={event => {
          const kind = Number(event.target.value);
          const plugin = effectChoices.find(plugin => plugin.kind === kind);
          if (!plugin) return;
          const parameters = plugin.parameters.map(parameter => parameter.default);
          setSlot(firstFree, {
            ...emptySlot, kind, parameters, wet: toWet(dryWet.default),
            colorHue: defaultEffectHue(firstFree, kind),
            rightSources: isStereoInput(plugin) ? 0 : null,
          });
        }}>
          <option value="" disabled>{firstFree < 0 ? 'Rack full'
            : effectChoices.length ? 'Add effect' : 'No VST3 effects available'}</option>
          {effectChoices.map(plugin => <option key={plugin.id} value={plugin.kind}
            disabled={effectType === 'vst3' && !hasFreeWorker(plugin.kind)}>{plugin.name}</option>)}
        </select>
      </div>
      {populated.map(({ slot, index, plugin }, position) => {
        const { rowProps, buttons } = controls(position);
        const controlCount = (plugin?.parameters.length ?? 0) + Number(slot.wet != null);
        return (
          <article className="effect-unit" data-effect-enabled={!slot.bypass} {...rowProps}
            data-stacked-controls={controlCount >= 3 ? '' : undefined}
            style={{ '--rack-effect-color': effectColor(index, slot) }} key={`${index}:${slot.kind}`}>
            <div className="rack-effect-heading">
              <EffectEnabled label={`Enable effect ${index + 1}`} checked={!slot.bypass} disabled={busy}
                onChange={checked => setSlot(index, { ...slot, bypass: !checked })} />
              <div>
                <h2>{plugin?.name ?? 'Unknown effect'} {index + 1}</h2>
                {plugin?.format !== 'internal' && vst3UnavailableSlots.includes(index + 1)
                  && <small>Plugin unavailable</small>}
              </div>
              {buttons}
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
            <div className="rack-effect-actions rack-fixed-controls">
              {slot.wet != null && <PluginParameter accessibleLabel={`Dry/Wet effect ${index + 1}`}
                parameter={dryWet} value={fromWet(slot.wet)} disabled={busy}
                update={mix => setSlot(index, { ...slot, wet: toWet(mix) })} />}
              <RackIconButton label={`Remove effect ${index + 1}`} disabled={busy}
                path="M3 6h18m-2 0-1 14H6L5 6m4 0V3h6v3m-5 4v6m4-6v6" onClick={() => remove(index)} />
            </div>
          </article>
        );
      })}
    </section>
  );
}
