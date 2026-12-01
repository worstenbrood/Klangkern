import React, { useEffect, useRef, useState } from 'react';
import './presets.css';

const presetsUrl = '/api/presets';
const maximumNameLength = 80;
const allSections = { audio: true, mixer: true, effects: true };
const sectionLabels = { audio: 'Audio settings', mixer: 'Mixer', effects: 'Effects' };
const hasSelection = sections => Object.keys(sectionLabels).some(key => sections?.[key]);

async function presetRequest(url, options) {
  const response = await fetch(url, options);
  const result = await response.json().catch(() => null);
  if (!response.ok) throw new Error(result?.detail ?? 'The preset request failed.');
  return result;
}

function SectionChoices({ legend, values, available = allSections, change, disabled }) {
  return (
    <fieldset className="preset-sections" disabled={disabled}>
      <legend>{legend}</legend>
      {Object.entries(sectionLabels).map(([key, label]) => (
        <label key={key}>
          <input type="checkbox" checked={Boolean(values?.[key])} disabled={!available?.[key]}
            onChange={event => change({ ...values, [key]: event.target.checked })} />
          {label}
        </label>
      ))}
    </fieldset>
  );
}

function PresetDialog({ mode, presets, preferredId, loading, readError, close, complete }) {
  const saving = mode === 'save';
  const title = saving ? 'Save preset' : 'Load preset';
  const dialog = useRef(null);
  const [name, setName] = useState('');
  const [selectedId, setSelectedId] = useState(preferredId);
  const [sections, setSections] = useState(() => saving ? allSections
    : presets.find(preset => preset.id === preferredId)?.sections ?? null);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState('');
  const selected = presets.find(preset => preset.id === selectedId);
  const ready = !pending && hasSelection(sections) && (saving ? name.trim() : selected && !loading);

  useEffect(() => { dialog.current.showModal(); }, []);

  function dismiss() {
    dialog.current?.close();
    close();
  }

  function choose(id) {
    setSelectedId(id);
    setSections(presets.find(preset => preset.id === id)?.sections ?? null);
  }

  async function submit(event) {
    event.preventDefault();
    if (!ready) return;
    setPending(true);
    setError('');
    try {
      const url = saving ? presetsUrl : `${presetsUrl}/${selected.id}/load`;
      const result = await presetRequest(url, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(saving ? { name, ...sections } : sections),
      });
      complete(saving ? result : selected);
      dismiss();
    } catch (error) {
      setError(error.message);
    } finally {
      setPending(false);
    }
  }

  return (
    <dialog ref={dialog} className="mixer-dialog preset-dialog" aria-labelledby="preset-dialog-title"
      onCancel={event => {
        event.preventDefault();
        if (!pending) dismiss();
      }}>
      <h2 id="preset-dialog-title">{title}</h2>
      <form aria-busy={pending} onSubmit={submit}>
        {saving ? <>
          <label htmlFor="preset-name">Preset name</label>
          <input id="preset-name" type="text" maxLength={maximumNameLength} value={name} disabled={pending}
            onChange={event => setName(event.target.value)} />
        </> : <>
          <label htmlFor="preset-choice">Saved preset</label>
          <select id="preset-choice" value={selectedId} disabled={pending || loading || presets.length === 0}
            onChange={event => choose(event.target.value)}>
            <option value="">{loading ? 'Loading presets…' : presets.length ? 'Select a preset' : 'No saved presets'}</option>
            {presets.map(preset => (
              <option key={preset.id} value={preset.id}>{preset.name} · {new Date(preset.savedAt).toLocaleString()}</option>
            ))}
          </select>
        </>}
        <SectionChoices legend={saving ? 'Sections to save' : 'Sections to load'} values={sections}
          available={saving ? allSections : selected?.sections ?? {}} change={setSections} disabled={pending} />
        {!saving && sections?.mixer && <p className="preset-note">Mixer restores the saved mute and solo states.</p>}
        {(error || (!saving && readError)) && <p className="mixer-error" role="alert">{error || readError}</p>}
        <div className="preset-dialog-actions">
          <button type="button" className="mixer-button" disabled={pending} onClick={dismiss}>Cancel</button>
          <button type="submit" className="mixer-button preset-primary" disabled={!ready}>
            {saving ? (pending ? 'Saving…' : 'Save') : (pending ? 'Loading…' : 'Load')}
          </button>
        </div>
      </form>
    </dialog>
  );
}

export function Presets({ revision }) {
  const [presets, setPresets] = useState([]);
  const [preferredId, setPreferredId] = useState('');
  const [loading, setLoading] = useState(true);
  const [readError, setReadError] = useState('');
  const [mode, setMode] = useState(null);
  const [feedback, setFeedback] = useState('');

  useEffect(() => {
    const lifetime = new AbortController();
    presetRequest(presetsUrl, { signal: lifetime.signal })
      .then(items => {
        if (lifetime.signal.aborted) return;
        setPresets(items);
        setReadError('');
      })
      .catch(error => { if (!lifetime.signal.aborted) setReadError(error.message); })
      .finally(() => { if (!lifetime.signal.aborted) setLoading(false); });
    return () => lifetime.abort();
  }, [revision]);

  function complete(preset) {
    if (mode === 'save') setPresets(current => [preset, ...current.filter(item => item.id !== preset.id)]);
    setPreferredId(preset.id);
    setFeedback(mode === 'save' ? `Saved ${preset.name}.` : `Loaded ${preset.name}.`);
  }

  return (
    <section className="preset-panel" aria-label="Preset actions">
      <div className="preset-actions">
        <button type="button" className="mixer-button preset-primary" aria-haspopup="dialog"
          onClick={() => setMode('save')}>Save preset</button>
        <button type="button" className="mixer-button" aria-haspopup="dialog"
          onClick={() => setMode('load')}>Load preset</button>
      </div>
      {feedback && <p className="preset-feedback" role="status">{feedback}</p>}
      {mode && <PresetDialog mode={mode} presets={presets} preferredId={preferredId} loading={loading}
        readError={readError} close={() => setMode(null)} complete={complete} />}
    </section>
  );
}
