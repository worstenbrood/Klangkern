import React, { useEffect, useState } from 'react';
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

export function Presets({ onAudioLoad }) {
  const [presets, setPresets] = useState([]);
  const [name, setName] = useState('');
  const [saveSections, setSaveSections] = useState(allSections);
  const [selectedId, setSelectedId] = useState('');
  const [loadSections, setLoadSections] = useState(null);
  const [busy, setBusy] = useState(true);
  const [feedback, setFeedback] = useState(null);
  const selected = presets.find(preset => preset.id === selectedId);

  useEffect(() => {
    const lifetime = new AbortController();
    presetRequest(presetsUrl, { signal: lifetime.signal })
      .then(setPresets)
      .catch(error => { if (!lifetime.signal.aborted) setFeedback({ error: error.message }); })
      .finally(() => { if (!lifetime.signal.aborted) setBusy(false); });
    return () => lifetime.abort();
  }, []);

  function choose(id) {
    setSelectedId(id);
    setLoadSections(presets.find(preset => preset.id === id)?.sections ?? null);
  }

  async function submit(event, url, payload, success) {
    event.preventDefault();
    setBusy(true);
    setFeedback(null);
    try {
      const result = await presetRequest(url, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(payload),
      });
      success(result);
    } catch (error) {
      setFeedback({ error: error.message });
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="audio-settings audio-presets" aria-labelledby="presets-heading" aria-busy={busy}>
      <h2 id="presets-heading">Presets</h2>
      <div className="preset-forms">
        <form aria-label="Save preset" onSubmit={event => submit(event, presetsUrl, { name, ...saveSections }, preset => {
          setPresets(current => [preset, ...current]);
          setName('');
          setSelectedId(preset.id);
          setLoadSections(preset.sections);
          setFeedback({ message: `Saved ${preset.name}.` });
        })}>
          <label htmlFor="preset-name">Preset name</label>
          <input id="preset-name" type="text" maxLength={maximumNameLength} value={name} disabled={busy}
            onChange={event => setName(event.target.value)} />
          <SectionChoices legend="Sections to save" values={saveSections} change={setSaveSections} disabled={busy} />
          <div className="settings-actions">
            <button type="submit" className="mixer-button"
              disabled={busy || !name.trim() || !hasSelection(saveSections)}>Save preset</button>
          </div>
        </form>
        <form aria-label="Load preset" onSubmit={event => submit(event, `${presetsUrl}/${selectedId}/load`, loadSections, () => {
          if (loadSections.audio) onAudioLoad();
          setFeedback({ message: `Loaded ${selected.name}.` });
        })}>
          <label htmlFor="preset-choice">Saved preset</label>
          <select id="preset-choice" value={selectedId} disabled={busy || presets.length === 0}
            onChange={event => choose(event.target.value)}>
            <option value="">{presets.length ? 'Select a preset' : 'No saved presets'}</option>
            {presets.map(preset => (
              <option key={preset.id} value={preset.id}>{preset.name} · {new Date(preset.savedAt).toLocaleString()}</option>
            ))}
          </select>
          <SectionChoices legend="Sections to load" values={loadSections} available={selected ? selected.sections : {}}
            change={setLoadSections} disabled={busy} />
          {loadSections?.mixer && <p className="preset-note">Mixer restores the saved mute and solo states.</p>}
          <div className="settings-actions">
            <button type="submit" className="mixer-button" disabled={busy || !selected || !hasSelection(loadSections)}>
              Load preset
            </button>
          </div>
        </form>
      </div>
      {feedback?.error && <p className="preset-feedback mixer-error" role="alert">{feedback.error}</p>}
      {feedback?.message && <p className="preset-feedback" role="status">{feedback.message}</p>}
    </section>
  );
}
