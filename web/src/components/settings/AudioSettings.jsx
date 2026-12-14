import React, { useCallback, useEffect, useState } from 'react';
import { VstViewSettings } from './VstViewSettings.jsx';
import { EffectRackSettings } from './EffectRackSettings.jsx';
import { Vst3Library } from './vst3-library/Vst3Library.jsx';

const settingsUrl = '/api/settings/audio';
const vst3SettingsUrl = '/api/settings/vst3';
const windowsVst3SettingsUrl = '/api/settings/vst3/windows';

function Vst3Settings({ settings, saving, setSaving, update, openLibrary }) {
  const [draft, setDraft] = useState(null);
  const [message, setMessage] = useState(null);
  const directory = draft ?? settings?.vst3Directory ?? '';
  const scanError = settings?.runtime?.vst3Error;

  async function saveFolder(event) {
    event.preventDefault();
    setSaving(true);
    setMessage(null);
    try {
      const response = await fetch(vst3SettingsUrl, {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ directory }),
      });
      const result = await response.json().catch(() => null);
      if (!response.ok) throw Error(result?.detail ?? 'Could not save the VST3 folder.');
      update({ vst3Directory: result.vst3Directory });
      setDraft(null);
      setMessage({ text: result.detail });
    } catch (error) {
      setMessage({ text: error.message, error: true });
    } finally {
      setSaving(false);
    }
  }

  async function saveWindowsSettings(enabled, backend) {
    setSaving(true);
    setMessage(null);
    try {
      const response = await fetch(windowsVst3SettingsUrl, {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ enabled, backend }),
      });
      const result = await response.json().catch(() => null);
      if (!response.ok) throw Error(result?.detail ?? 'Could not save Windows VST3 support.');
      update(result);
      setMessage({ text: 'Windows VST3 setting saved. Check audio status before unmuting.' });
    } catch (error) {
      setMessage({ text: error.message, error: true });
    } finally {
      setSaving(false);
    }
  }

  return (
    <form className="vst3-settings" onSubmit={saveFolder} aria-labelledby="vst3-settings-heading">
      <h2 id="vst3-settings-heading">VST3</h2>
      <label htmlFor="vst3-directory">VST3 folder on the Pi</label>
      <input id="vst3-directory" type="text" spellCheck={false} autoCapitalize="none" autoComplete="off"
        aria-describedby="vst3-scan-hint" value={directory} disabled={!settings || saving}
        onChange={event => setDraft(event.target.value)} />
      <p className="active-audio-card" id="vst3-scan-hint">Rescanning restarts audio with outputs muted.</p>
      <label className="vst-view-checkbox">
        <input type="checkbox" checked={settings?.windowsVst3Enabled ?? false}
          disabled={!settings?.windowsVst3Configured || saving} aria-describedby="windows-vst3-hint"
          onChange={event => saveWindowsSettings(event.target.checked)} />
        Windows VST3
      </label>
      <p className="active-audio-card" id="windows-vst3-hint">
        {settings && !settings.windowsVst3Configured
          ? 'The Windows VST3 runtime is not configured on this Pi.'
          : 'Changing this setting restarts audio with outputs muted.'}
      </p>
      {settings?.windowsVst3Backends?.length > 0 && <>
        <label htmlFor="windows-vst3-backend">Windows VST3 backend</label>
        <select id="windows-vst3-backend" value={settings.windowsVst3Backend}
          disabled={saving || settings.windowsVst3Backends.length < 2}
          onChange={event => saveWindowsSettings(settings.windowsVst3Enabled, event.target.value)}>
          {settings.windowsVst3Backends.map(backend =>
            <option key={backend} value={backend}>{backend === 'fex-arm64ec' ? 'FEX (ARM64EC)' : 'Box64'}</option>)}
        </select>
      </>}
      {scanError && scanError !== message?.text && <p role="alert">{scanError}</p>}
      {message && <p role={message.error ? 'alert' : 'status'}>{message.text}</p>}
      <div className="settings-actions vst3-settings-actions">
        <button type="button" className="mixer-button" aria-haspopup="dialog" disabled={saving}
          onClick={openLibrary}>Manage VST3 plug-ins</button>
        <button type="submit" className="mixer-button" disabled={!settings || saving || !directory.trim()}>Save &amp; rescan</button>
      </div>
    </form>
  );
}

export function AudioSettings({ data, revision, runtime }) {
  const [settings, setSettings] = useState(null);
  const [choice, setChoice] = useState(null);
  const [parameters, setParameters] = useState({});
  const [feedback, setFeedback] = useState('');
  const [saving, setSaving] = useState(false);
  const [libraryOpen, setLibraryOpen] = useState(false);
  const closeLibrary = useCallback(() => setLibraryOpen(false), []);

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
      <EffectRackSettings settings={settings} saving={saving} setSaving={setSaving}
        update={changes => setSettings(current => ({ ...current, ...changes }))} />
      <Vst3Settings settings={settings} saving={saving} setSaving={setSaving}
        openLibrary={() => setLibraryOpen(true)}
        update={changes => setSettings(current => ({ ...current, ...changes }))} />
      {libraryOpen && <Vst3Library plugins={data?.effectPlugins} bundleKinds={settings?.runtime?.vst3BundleKinds}
        scanError={settings?.runtime?.vst3Error} online={Boolean(data)} saving={saving} setSaving={setSaving}
        close={closeLibrary} />}
      <VstViewSettings />
    </div>
  );
}
