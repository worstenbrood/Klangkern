import React, { useEffect, useRef, useState } from 'react';
import { PresetList, PresetSummary } from './PresetList.jsx';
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

function PresetDialog({ preset, close, complete, removed }) {
  const saving = !preset;
  const dialog = useRef(null);
  const removeTrigger = useRef(null);
  const [name, setName] = useState('');
  const [sections, setSections] = useState(preset?.sections ?? allSections);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState('');
  const [confirmRemoval, setConfirmRemoval] = useState(false);
  const title = confirmRemoval ? 'Remove preset?' : saving ? 'Save preset' : 'Load preset';
  const ready = !pending && hasSelection(sections) && (!saving || name.trim().length > 0);

  useEffect(() => { dialog.current.showModal(); }, []);

  function dismiss() {
    dialog.current?.close();
    close();
  }

  function cancelRemoval() {
    setError('');
    setConfirmRemoval(false);
    requestAnimationFrame(() => removeTrigger.current?.focus());
  }

  function cancel(event) {
    event.preventDefault();
    if (pending) return;
    if (confirmRemoval) cancelRemoval();
    else dismiss();
  }

  async function remove(event) {
    event.preventDefault();
    if (pending) return;
    setPending(true);
    setError('');
    try {
      await presetRequest(`${presetsUrl}/${preset.id}`, { method: 'DELETE' });
      removed(preset);
      dismiss();
    } catch (error) {
      setError(error.message);
    } finally {
      setPending(false);
    }
  }

  async function submit(event) {
    event.preventDefault();
    if (!ready) return;
    setPending(true);
    setError('');
    try {
      const url = saving ? presetsUrl : `${presetsUrl}/${preset.id}/load`;
      const result = await presetRequest(url, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(saving ? { name, ...sections } : sections),
      });
      complete(saving ? result : preset);
      dismiss();
    } catch (error) {
      setError(error.message);
    } finally {
      setPending(false);
    }
  }

  return (
    <dialog ref={dialog} className="mixer-dialog preset-dialog" aria-labelledby="preset-dialog-title"
      aria-describedby={confirmRemoval ? 'preset-remove-description' : undefined}
      onKeyDown={event => { if (event.key === 'Escape') cancel(event); }}
      onCancel={event => { if (event.cancelable) cancel(event); }}
      onClose={() => {
        if (!pending && !confirmRemoval) close();
        else {
          dialog.current.showModal();
          if (!pending) cancelRemoval();
        }
      }}>
      <h2 id="preset-dialog-title">{title}</h2>
      {confirmRemoval ? <form key="remove" aria-busy={pending} onSubmit={remove}>
        <p id="preset-remove-description">“{preset.name}” will be permanently removed.</p>
        {error && <p className="mixer-error" role="alert">{error}</p>}
        <div className="preset-dialog-actions">
          <button type="button" className="mixer-button" autoFocus disabled={pending} onClick={cancelRemoval}>Cancel</button>
          <button type="submit" className="mixer-button preset-danger" disabled={pending}>
            {pending ? 'Removing…' : 'Remove'}
          </button>
        </div>
      </form> : <form key="save-or-load" aria-busy={pending} onSubmit={submit}>
        {saving ? <>
          <label htmlFor="preset-name">Preset name</label>
          <input id="preset-name" type="text" maxLength={maximumNameLength} value={name} disabled={pending}
            onChange={event => setName(event.target.value)} />
        </> : <div className="preset-dialog-summary"><PresetSummary preset={preset} /></div>}
        <SectionChoices legend={saving ? 'Sections to save' : 'Sections to load'} values={sections}
          available={preset?.sections ?? allSections} change={setSections} disabled={pending} />
        {!saving && sections?.mixer && <p className="preset-note">Mixer restores the saved mute and solo states.</p>}
        {error && <p className="mixer-error" role="alert">{error}</p>}
        <div className="preset-dialog-actions">
          {!saving && <button ref={removeTrigger} type="button" className="mixer-button preset-danger preset-remove-trigger"
            disabled={pending} onClick={() => { setError(''); setConfirmRemoval(true); }}>Remove</button>}
          <button type="button" className="mixer-button" disabled={pending} onClick={dismiss}>Cancel</button>
          <button type="submit" className="mixer-button preset-primary" disabled={!ready}>
            {saving ? (pending ? 'Saving…' : 'Save') : (pending ? 'Loading…' : 'Load')}
          </button>
        </div>
      </form>}
    </dialog>
  );
}

export function Presets({ revision }) {
  const [presets, setPresets] = useState([]);
  const [loading, setLoading] = useState(true);
  const [readError, setReadError] = useState('');
  const [dialog, setDialog] = useState(null);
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
    if (dialog.saving) setPresets(current => [preset, ...current.filter(item => item.id !== preset.id)]);
    setFeedback(dialog.saving ? `Saved ${preset.name}.` : `Loaded ${preset.name}.`);
  }

  function removed(preset) {
    setPresets(current => current.filter(item => item.id !== preset.id));
    setFeedback(`Removed ${preset.name}.`);
  }

  return (
    <section className="preset-panel" aria-label="Presets">
      <div className="preset-actions">
        <button type="button" className="mixer-button preset-primary" aria-haspopup="dialog"
          onClick={() => setDialog({ saving: true })}>Save preset</button>
      </div>
      {feedback && <p className="preset-feedback" role="status">{feedback}</p>}
      <PresetList presets={presets} loading={loading} readError={readError}
        select={preset => setDialog({ preset })} />
      {dialog && <PresetDialog preset={dialog.preset} close={() => setDialog(null)} complete={complete} removed={removed} />}
    </section>
  );
}
