import React, { useEffect, useRef, useState } from 'react';

const libraryUrl = '/api/settings/vst3/library';
const maxUploadBytes = 64 * 1024 * 1024;
const windowsSuffix = ' (Windows)';

async function installedBundles(signal) {
  const response = await fetch(libraryUrl, { signal });
  if (!response.ok) throw Error('Could not read the installed VST3 bundles.');
  return response.json();
}

export function Vst3Library({ plugins, online, saving, setSaving, close }) {
  const dialog = useRef(null);
  const [file, setFile] = useState(null);
  const [bundles, setBundles] = useState(null);
  const [confirm, setConfirm] = useState(null);
  const [message, setMessage] = useState(null);
  const [pendingScan, setPendingScan] = useState(false);
  const catalog = (plugins ?? []).filter(plugin => plugin.format === 'vst3');

  useEffect(() => {
    dialog.current.showModal();
    const lifetime = new AbortController();
    installedBundles(lifetime.signal).then(result => {
      if (!lifetime.signal.aborted) setBundles(result);
    }).catch(error => {
      if (!lifetime.signal.aborted) setMessage({ error: true, text: error.message });
    });
    return () => lifetime.abort();
  }, []);

  async function submit(event) {
    event.preventDefault();
    if (!file || saving) return;
    if (file.size > maxUploadBytes) {
      setMessage({ error: true, text: 'Choose a file up to 64 MiB.' });
      return;
    }
    const form = event.currentTarget;
    setSaving(true);
    setMessage({ text: 'Uploading and scanning in isolation…' });
    try {
      const response = await fetch(`${libraryUrl}?name=${encodeURIComponent(file.name)}`, {
        method: 'PUT',
        headers: { 'Content-Type': 'application/octet-stream' },
        body: file,
      });
      const result = await response.json().catch(() => null);
      if (!response.ok) throw Error(result?.detail ?? 'The Pi could not scan or install this file.');
      setMessage({ text: `Installed ${result.names.join(', ')}. Rescan to make it available in Effects.` });
      setPendingScan(true);
      setFile(null);
      form.reset();
      setBundles(await installedBundles());
    } catch (error) {
      setMessage({ error: true, text: error.message });
    } finally {
      setSaving(false);
    }
  }

  async function apply() {
    setSaving(true);
    try {
      const response = await fetch(`${libraryUrl}/rescan`, { method: 'PUT' });
      if (!response.ok) {
        const result = await response.json().catch(() => null);
        throw Error(result?.detail ?? 'The Pi could not start the rescan.');
      }
      setPendingScan(false);
      setMessage({ text: 'Rescan requested. Check audio status before unmuting.' });
    } catch (error) {
      setMessage({ error: true, text: error.message });
    } finally {
      setSaving(false);
    }
  }

  async function remove() {
    if (!confirm || saving) return;
    setSaving(true);
    setMessage({ text: 'Checking whether the plug-in is in use…' });
    try {
      const response = await fetch(`${libraryUrl}?id=${encodeURIComponent(confirm.id)}`, { method: 'DELETE' });
      if (!response.ok) {
        const result = await response.json().catch(() => null);
        throw Error(result?.detail ?? 'The Pi could not remove this VST3 bundle.');
      }
      setBundles(current => current.filter(bundle => bundle.id !== confirm.id));
      setMessage({ text: `Removed ${confirm.name}. Rescan to update Effects.` });
      setConfirm(null);
      setPendingScan(true);
    } catch (error) {
      setMessage({ error: true, text: error.message });
    } finally {
      setSaving(false);
    }
  }

  return (
    <dialog ref={dialog} className="mixer-dialog vst3-library-dialog"
      aria-labelledby="vst3-library-heading" onClose={close}
      onCancel={event => { if (saving) event.preventDefault(); }}>
      <header className="vst3-library-heading">
        <h2 id="vst3-library-heading">Manage VST3 plug-ins</h2>
        <button type="button" className="mixer-button" disabled={saving} onClick={() => dialog.current.close()}>Close</button>
      </header>
      <h3>Installed bundles</h3>
      {bundles?.length ? (
        <ul className="vst3-library-list" aria-label="Installed VST3 bundles">
          {bundles.map(bundle => (
            <li key={bundle.id}>
              <span>{bundle.name}</span>
              <span>{bundle.windows ? 'Windows x64' : 'Linux ARM64'}</span>
              <button type="button" className="mixer-button preset-danger" aria-label={`Remove ${bundle.name}`}
                disabled={saving} onClick={() => setConfirm(bundle)}>Remove</button>
            </li>
          ))}
        </ul>
      ) : <p className="active-audio-card">{bundles ? 'No installed VST3 bundles.' : 'Loading installed bundles…'}</p>}
      {confirm && <div className="vst3-library-confirm">
        <p>Remove {confirm.name}?</p>
        <button type="button" className="mixer-button" disabled={saving} onClick={() => setConfirm(null)}>Cancel</button>
        <button type="button" className="mixer-button preset-danger" disabled={saving} onClick={remove}>Remove bundle</button>
      </div>}
      <details className="vst3-library-catalog">
        <summary>Active catalog ({catalog.length})</summary>
      {catalog.length ? (
        <ul className="vst3-library-list" aria-label="Active VST3 catalog">
          {catalog.map(plugin => {
            const windows = plugin.name.endsWith(windowsSuffix);
            return <li key={plugin.kind}>
              <span>{windows ? plugin.name.slice(0, -windowsSuffix.length) : plugin.name}</span>
              <span>{windows ? 'Windows x64' : 'Linux ARM64'}</span>
            </li>;
          })}
        </ul>
      ) : <p className="active-audio-card">{online ? 'No VST3 plug-ins in the active catalog.' : 'The audio engine is offline.'}</p>}
      </details>
      <form className="vst3-library" onSubmit={submit}>
      <label htmlFor="vst3-upload">VST3 binary or ZIP containing one plug-in</label>
      <input id="vst3-upload" type="file" accept=".vst3,.zip" disabled={saving}
        onChange={event => setFile(event.target.files[0] ?? null)} />
      <p className="active-audio-card">Upload checks the plug-in without restarting audio. Applying the catalog restarts audio with outputs muted.</p>
      {message && <p role={message.error ? 'alert' : 'status'}>{message.text}</p>}
      <div className="settings-actions">
        <button type="submit" className="mixer-button" disabled={!file || saving}>Upload &amp; scan</button>
        <button type="button" className={`mixer-button${pendingScan ? ' preset-primary' : ''}`}
          disabled={saving} onClick={apply}>Rescan catalog</button>
      </div>
      </form>
    </dialog>
  );
}
