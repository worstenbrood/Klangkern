import React, { useEffect, useMemo, useState } from 'react';
import { createPortal } from 'react-dom';
import { PluginParameter } from './PluginParameter.jsx';
import { useEffectReorder } from './EffectReorder.jsx';
import { EffectEnabled } from './EffectEnabled.jsx';
import { defaultEffectHue, effectColor } from '../patchbay/patchbayColors.js';
import { RackIconButton } from './RackIconButton.jsx';
import { useEditorPreviews } from '../editor/useEditorPreviews.js';
import { RackEditorCanvas } from '../editor/RackEditorCanvas.jsx';
import { useRackEdits } from './useRackEdits.js';
import { effectViewKeys, readEffectViews, storeEffectViews } from './effectViewPreferences.js';
import { readVstViewSettings } from '../settings/vstViewSettings.js';
import { disconnectedRoute, effectSources, isStereoInput, leftSource, populatedSlots, replaceSlot, rightSource, stacksEffectControls, writeEffectSources } from './rackSlots.js';
import './effect-rack.css';

const emptySlot = { kind: 0, sources: 0, bypass: false, parameters: [] };
const dryWet = { name: 'Dry/Wet', type: 'float', min: -1, max: 1, step: 0.05, default: 0, unit: '' };
const toWet = mix => (mix + 1) / 2;
const fromWet = wet => wet * 2 - 1;
const editorIcon = 'M3 5h18v14H3zM3 9h18';
const parametersIcon = 'M5 4v16m7-16v16m7-16v16M3 9h4m3 6h4m3-8h4';
const isWindowsEffect = plugin => plugin?.format === 'vst3' && plugin.name.endsWith(' (Windows)');

export const EffectRackPanel = React.memo(function EffectRackPanel({
  rack, plugins, vst3AvailableKinds, vst3UnavailableSlots, save, busy, effectType, setEffectType,
  hiddenEffectKinds, toolbar, deviceProfile, limit = rack.slots.length,
}) {
  const firstFree = rack.slots.findIndex(slot => !slot.kind);
  const rackFull = firstFree < 0 || rack.slots.filter(slot => slot.kind).length >= limit;
  const disconnected = disconnectedRoute(rack);
  const populated = useMemo(() => populatedSlots(rack, plugins, hiddenEffectKinds), [rack, plugins, hiddenEffectKinds]);
  const effectChoices = useMemo(() => plugins.filter(plugin => plugin.format === effectType
    && !hiddenEffectKinds?.includes(plugin.kind)), [plugins, effectType, hiddenEffectKinds]);
  const setSlot = (index, value) => save(replaceSlot(rack, index, value));
  const [nativeViews, setNativeViews] = useState(() => readEffectViews(deviceProfile));
  const viewKeys = useMemo(() => effectViewKeys(rack.slots), [rack.slots]);
  useEffect(() => { storeEffectViews(deviceProfile, nativeViews); }, [deviceProfile, nativeViews]);
  const [vstView] = useState(readVstViewSettings);
  const queueEdit = useRackEdits(rack, busy, save);
  const openEditors = useMemo(() => {
    const occurrences = new Map();
    return populated.flatMap(({ index, plugin }) => {
      if (plugin?.format !== 'vst3') return [];
      const classId = plugin.id.toUpperCase();
      const occurrence = occurrences.get(classId) ?? 0;
      occurrences.set(classId, occurrence + 1);
      return nativeViews.has(viewKeys[index]) ? [{ classId, occurrence }] : [];
    });
  }, [populated, nativeViews, viewKeys]);
  const { phase, editors, send, sharedWindows } = useEditorPreviews(openEditors.length > 0, applyNativeEdit, vstView.frameRate, openEditors);
  const instances = new Map();
  function toggleNativeView(index, plugin, native) {
    setNativeViews(previous => {
      const next = new Set(previous);
      if (native) next.delete(viewKeys[index]);
      else next.add(viewKeys[index]);
      if (!native && !sharedWindows && isWindowsEffect(plugin)) {
        for (const other of populated) {
          if (other.index !== index && isWindowsEffect(other.plugin)) next.delete(viewKeys[other.index]);
        }
      }
      return next;
    });
  }

  const { groupProps, controls } = useEffectReorder(rack, populated, save, busy);

  function applyNativeEdit(id, parameter, value) {
    const editor = editors.find(editor => editor.id === id);
    if (!editor) return;
    const occurrence = editors.filter(candidate => candidate.classId === editor.classId).indexOf(editor);
    const target = populated.filter(({ plugin }) => plugin?.format === 'vst3'
      && plugin.id.toUpperCase() === editor.classId)[occurrence];
    if (!target || !nativeViews.has(viewKeys[target.index])) return;
    const parameterIndex = target.plugin.parameters.findIndex(candidate => candidate.id === parameter);
    if (parameterIndex >= 0) queueEdit(target.index, target.slot, { parameter: parameterIndex, value });
  }

  function hasFreeWorker(kind) {
    const available = vst3AvailableKinds.filter(value => value === kind).length;
    const used = populated.filter(({ slot, index }) => slot.kind === kind && !vst3UnavailableSlots.includes(index + 1)).length;
    return available > used;
  }


  function remove(index) {
    const left = leftSource(rack, index);
    const right = rightSource(rack, index);
    const remaining = sources => sources.filter(source => source !== left && source !== right);
    save({
      ...rack,
      slots: rack.slots.map((slot, i) => {
        if (i === index) return emptySlot;
        if (!slot.kind) return slot;
        const updated = writeEffectSources(slot, remaining(effectSources(slot)));
        return slot.rightSources == null ? updated
          : writeEffectSources(updated, remaining(effectSources(slot, true)), true);
      }),
      routes: rack.routes.map(route => route === left || route === right ? disconnected : route),
    });
  }

  const selectors = (
    <div className="rack-add">
      <select aria-label="Effect type" value={effectType} onChange={event => setEffectType(event.target.value)}>
        <option value="internal">Internal</option>
        <option value="vst3">VST3</option>
      </select>
      <select aria-label="Add effect" value="" disabled={busy || rackFull} onChange={event => {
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
        <option value="" disabled>{rackFull ? `Rack limit reached (${limit})`
          : effectChoices.length ? 'Add effect' : 'No VST3 effects available'}</option>
        {effectChoices.map(plugin => <option key={plugin.id} value={plugin.kind}
          disabled={effectType === 'vst3' && !hasFreeWorker(plugin.kind)}>{plugin.name}</option>)}
      </select>
    </div>
  );
  return (
    <section className="effects-rack" aria-label="Effects rack" {...groupProps}>
      {toolbar ? createPortal(selectors, toolbar) : selectors}
      {populated.map(({ slot, index, plugin }, position) => {
        const rowProps = controls(position);
        const vst3 = plugin?.format === 'vst3';
        const native = vst3 && nativeViews.has(viewKeys[index]);
        const classId = vst3 ? plugin.id.toUpperCase() : null;
        const instance = instances.get(classId) ?? 0;
        if (vst3) instances.set(classId, instance + 1);
        const editor = native ? editors.filter(editor => editor.classId === classId)[instance] : null;
        return (
          <article className="effect-unit" data-effect-enabled={!slot.bypass} {...rowProps}
            data-native-editor={native || undefined}
            data-stacked-controls={stacksEffectControls(slot, plugin) ? '' : undefined}
            style={{ '--rack-effect-color': effectColor(index, slot) }} key={`${index}:${slot.kind}`}>
            <div className="rack-effect-content">
              <div className="rack-effect-heading">
                <EffectEnabled label={`Enable effect ${index + 1}`} checked={!slot.bypass} disabled={busy}
                  onChange={checked => queueEdit(index, slot, { bypass: !checked })} />
                <div>
                  <h2>{plugin?.name ?? 'Unknown effect'} {index + 1}</h2>
                  {plugin?.format !== 'internal' && vst3UnavailableSlots.includes(index + 1)
                    && <small>Plugin unavailable</small>}
                </div>
              </div>
              {native ? (
                <div className="rack-editor-preview">
                  {phase === 'connected' && editor?.status === 'ready'
                    ? <RackEditorCanvas editor={editor} send={send} settings={vstView}
                      values={plugin.parameters.map((parameter, i) => [Number(parameter.id), slot.parameters[i]])} />
                    : <p role="status">{editor?.status === 'starting'
                      ? (isWindowsEffect(plugin) ? 'Starting Windows editor. This can take a moment…' : 'Starting Linux editor…')
                      : phase === 'connecting' || editor?.status === 'loading'
                        ? 'Opening native preview…' : 'Native preview unavailable. Switch to the effect parameters to make adjustments.'}</p>}
                </div>
              ) : <div className="rack-parameters">
                {plugin?.parameters.map((parameter, parameterIndex) => (
                  <PluginParameter key={parameter.id} accessibleLabel={`${parameter.name} effect ${index + 1}`}
                    parameter={parameter} disabled={busy}
                    value={slot.parameters[parameterIndex]} update={value => setSlot(index, {
                      ...slot,
                      parameters: slot.parameters.map((current, position) => position === parameterIndex ? value : current),
                    })} />
                ))}
              </div>}
            </div>
            <div className="rack-effect-actions rack-fixed-controls">
              {vst3 && <RackIconButton className="mixer-button rack-icon rack-editor-toggle"
                label={`${native ? 'Show parameters for' : 'Show native editor for'} ${plugin.name} ${index + 1}`}
                path={native ? parametersIcon : editorIcon} aria-pressed={native}
                onClick={() => toggleNativeView(index, plugin, native)} />}
              {slot.wet != null && <PluginParameter accessibleLabel={`Dry/Wet effect ${index + 1}`}
                parameter={dryWet} value={fromWet(slot.wet)} disabled={busy}
                update={mix => setSlot(index, { ...slot, wet: toWet(mix) })} />}
              <RackIconButton className="mixer-button rack-icon rack-remove-effect"
                label={`Remove effect ${index + 1}`} disabled={busy}
                path="M3 6h18m-2 0-1 14H6L5 6m4 0V3h6v3m-5 4v6m4-6v6" onClick={() => remove(index)} />
            </div>
          </article>
        );
      })}
    </section>
  );
});
