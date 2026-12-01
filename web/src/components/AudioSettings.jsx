import React, { useEffect, useState } from 'react';

const settingsUrl = '/api/settings/audio';

export function AudioSettings({ revision, runtime }) {
  const [settings, setSettings] = useState(null);
  const [choice, setChoice] = useState(null);
  const [parameters, setParameters] = useState({});
  const [feedback, setFeedback] = useState('');
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    const lifetime = new AbortController();
    async function refresh() {
      try {
        const response = await fetch(settingsUrl, { signal: lifetime.signal });
        if (!response.ok) throw Error('Could not read audio settings.');
        const latest = await response.json();
        if (!lifetime.signal.aborted) setSettings(latest);
      } catch (error) {
        if (!lifetime.signal.aborted) setFeedback(error.message);
      }
    }
    refresh();
    return () => lifetime.abort();
  }, [revision, runtime]);

  const selected = choice ?? settings?.selected ?? '';
  const active = settings?.runtime?.active;
  const activeLabel = active ? settings.devices.find(device => device.id === active)?.label ?? active : null;
  const fields = [
    { key: 'sampleRate', label: 'Sample rate', options: 'sampleRates', format: value => `${value / 1000} kHz` },
    { key: 'bitDepth', label: 'PCM bit depth', options: 'bitDepths', format: value => value ? `${value}-bit` : 'Auto' },
    { key: 'bufferSize', label: 'Buffer size', options: 'bufferSizes', format: value => `${value} samples` },
  ];
  async function save(event) {
    event.preventDefault();
    setSaving(true);
    setFeedback('');
    try {
      const response = await fetch(settingsUrl, {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ id: selected, ...parameters }),
      });
      if (!response.ok) throw Error('Could not save this audio device.');
      const saved = await response.json();
      setSettings(current => ({ ...current, ...saved }));
      setChoice(null);
      setParameters({});
      setFeedback('Saved. Audio pauses briefly when new settings are applied.');
    } catch (error) {
      setFeedback(error.message);
    } finally {
      setSaving(false);
    }
  }

  return (
    <div className="audio-settings">
      <form onSubmit={save}>
        <h2 id="audio-settings-heading">Audio settings</h2>
        <p className="active-audio-card">Active card: {activeLabel ?? (settings ? 'None' : 'Loading…')}</p>
        <label htmlFor="audio-device">Sound card</label>
        <select id="audio-device" value={selected} onChange={event => setChoice(event.target.value)} disabled={saving}>
          <option value="">Select a sound card</option>
          {selected && !settings?.devices.some(device => device.id === selected) &&
            <option value={selected} disabled>{selected} (unavailable)</option>}
          {settings?.devices.map(device => (
            <option value={device.id} key={device.id}>
              {device.label} · {device.capture && device.playback ? 'IN + OUT' : device.capture ? 'IN' : 'OUT'}
            </option>
          ))}
        </select>
        {settings?.options && fields.map(({ key, label, options, format }) => (
          <React.Fragment key={key}>
            <label htmlFor={`audio-${key}`}>{label}</label>
            <select id={`audio-${key}`} value={parameters[key] ?? settings[key]} disabled={saving}
              onChange={event => setParameters(current => ({ ...current, [key]: Number(event.target.value) }))}>
              {settings.options[options].map(value => <option key={value} value={value}>{format(value)}</option>)}
            </select>
          </React.Fragment>
        ))}
        {settings?.runtime?.error && <p role="alert">{settings.runtime.error}</p>}
        {feedback && <p role="status">{feedback}</p>}
        <div className="settings-actions">
          <button type="submit" className="mixer-button"
            disabled={saving || !settings?.devices.some(device => device.id === selected)}>Save</button>
        </div>
      </form>
    </div>
  );
}
