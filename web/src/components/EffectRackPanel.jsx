import React, { useMemo, useRef, useState } from 'react';
import { PluginParameter } from './PluginParameter.jsx';
import { EffectEnabled } from './EffectEnabled.jsx';
import { defaultEffectHue, effectColor } from './patchbayColors.js';
import { RackIconButton } from './RackIconButton.jsx';
import { disconnectedRoute, isStereoInput, leftSource, moveEffect, populatedSlots, replaceSlot, rightSource, sourceBit } from './rackSlots.js';
import './effect-rack.css';

const emptySlot = { kind: 0, sources: 0, bypass: false, parameters: [] };
const dryWet = { name: 'Dry/Wet', type: 'float', min: -1, max: 1, step: 0.05, default: 0, unit: '' };
const toWet = mix => (mix + 1) / 2;
const fromWet = wet => wet * 2 - 1;

export function EffectRackPanel({ rack, plugins, vst3AvailableKinds, vst3UnavailableSlots, save, busy, effectType, setEffectType }) {
  const drag = useRef(null);
  const [dropSlot, setDropSlot] = useState(null);
  const firstFree = rack.slots.findIndex(slot => !slot.kind);
  const disconnected = disconnectedRoute(rack);
  const populated = useMemo(() => populatedSlots(rack, plugins), [rack, plugins]);
  const effectChoices = useMemo(() => plugins.filter(plugin => plugin.format === effectType), [plugins, effectType]);
  const setSlot = (index, value) => save(replaceSlot(rack, index, value));

  function finishDrag() {
    drag.current = null;
    setDropSlot(null);
  }

  function dragTarget(event) {
    const row = document.elementFromPoint(event.clientX, event.clientY)?.closest('[data-effect-slot]');
    return row ? Number(row.dataset.effectSlot) : null;
  }

  function move(from, to) {
    const next = moveEffect(rack, from, to);
    finishDrag();
    if (!busy && next !== rack) save(next);
  }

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
    <section className="effects-rack" aria-label="Effects rack"
      onPointerMove={event => {
        const active = drag.current;
        if (active?.pointerId !== event.pointerId) return;
        const target = dragTarget(event);
        setDropSlot(target === active.index ? null : target);
      }}
      onPointerUp={event => {
        const active = drag.current;
        if (active?.pointerId !== event.pointerId) return;
        if (active.revision === rack.revision) move(active.index, dragTarget(event));
        else finishDrag();
      }}
      onPointerCancel={finishDrag} onLostPointerCapture={finishDrag}>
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
      {populated.map(({ slot, index, plugin }, position) => (
        <article className="effect-unit" data-effect-enabled={!slot.bypass}
          data-effect-slot={index}
          data-reorderable={populated.length > 1}
          data-drag-ready={!busy && populated.length > 1}
          data-drop-target={dropSlot === index}
          tabIndex={populated.length > 1 ? 0 : undefined}
          aria-keyshortcuts={populated.length > 1 ? 'Alt+ArrowUp Alt+ArrowDown' : undefined}
          onKeyDown={event => {
            if (event.target !== event.currentTarget || !event.altKey) return;
            const offset = event.key === 'ArrowUp' ? -1 : event.key === 'ArrowDown' ? 1 : 0;
            if (!offset) return;
            event.preventDefault();
            move(index, populated[position + offset]?.index);
          }}
          onPointerDown={event => {
            if (busy || populated.length < 2 || event.pointerType === 'touch' ||
                !event.isPrimary || event.button !== 0 ||
                event.target.closest('button, input, label, .knob')) return;
            event.preventDefault();
            drag.current = { pointerId: event.pointerId, revision: rack.revision, index };
            event.currentTarget.setPointerCapture(event.pointerId);
          }}
          style={{ '--rack-effect-color': effectColor(index, slot) }} key={`${index}:${slot.kind}`}>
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
            {slot.wet != null && <PluginParameter accessibleLabel={`Dry/Wet effect ${index + 1}`}
              parameter={dryWet} value={fromWet(slot.wet)} disabled={busy}
              update={mix => setSlot(index, { ...slot, wet: toWet(mix) })} />}
          </div>
          <div className="rack-effect-actions">
            {populated.length > 1 && <div className="rack-reorder-buttons">
              <RackIconButton label={`Move effect ${index + 1} up`} path="m6 15 6-6 6 6"
                disabled={busy || position === 0} onClick={() => move(index, populated[position - 1].index)} />
              <RackIconButton label={`Move effect ${index + 1} down`} path="m6 9 6 6 6-6"
                disabled={busy || position === populated.length - 1} onClick={() => move(index, populated[position + 1].index)} />
            </div>}
            <RackIconButton label={`Remove effect ${index + 1}`} disabled={busy}
              path="M3 6h18m-2 0-1 14H6L5 6m4 0V3h6v3m-5 4v6m4-6v6" onClick={() => remove(index)} />
          </div>
        </article>
      ))}
    </section>
  );
}
