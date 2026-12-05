import React, { memo, useEffect, useMemo, useRef, useState } from 'react';
import { libraryRows } from './catalog.js';
import { LibraryTable } from './LibraryTable.jsx';
import { installedBundles, maxUploadBytes, removeBundle, rescanCatalog, uploadBundle } from './libraryApi.js';
import './vst3-library.css';

export const Vst3Library = memo(function Vst3Library({ plugins, bundleKinds, scanError, online, saving, setSaving, close }) {
  const dialog = useRef(null);
  const [file, setFile] = useState(null);
  const [bundles, setBundles] = useState(null);
  const [confirm, setConfirm] = useState(null);
  const [message, setMessage] = useState(null);
  const [pendingScan, setPendingScan] = useState(false);
  const rows = useMemo(() => libraryRows(bundles ?? [], plugins, bundleKinds), [bundles, plugins, bundleKinds]);

  useEffect(() => {
    if (!dialog.current.open) dialog.current.showModal();
    const lifetime = new AbortController();
    installedBundles(lifetime.signal).then(result => {
      if (!lifetime.signal.aborted) setBundles(result);
    }).catch(error => {
      if (!lifetime.signal.aborted) setMessage({ error: true, text: error.message });
    });
    return () => lifetime.abort();
  }, []);

  async function save(operation) {
    if (saving) return;
    setSaving(true);
    try {
      await operation();
    } catch (error) {
      setMessage({ error: true, text: error.message });
    } finally {
      setSaving(false);
    }
  }

  function submit(event) {
    event.preventDefault();
    if (!file || saving) return;
    if (file.size > maxUploadBytes) {
      setMessage({ error: true, text: 'Choose a file up to 64 MiB.' });
      return;
    }
    const form = event.currentTarget;
    void save(async () => {
      setMessage({ text: 'Uploading and scanning in isolation…' });
      const result = await uploadBundle(file);
      setPendingScan(true);
      setFile(null);
      form.reset();
      setMessage({ text: `Installed ${result.names.join(', ')}. Rescan to make it available in Effects.` });
      setBundles(await installedBundles());
    });
  }

  function apply() {
    void save(async () => {
      await rescanCatalog();
      setPendingScan(false);
      setMessage({ text: 'Catalog rescan requested.' });
    });
  }

  function remove() {
    if (!confirm) return;
    void save(async () => {
      setMessage({ text: 'Checking whether the plug-in is in use…' });
      await removeBundle(confirm.id);
      setBundles(current => current.filter(bundle => bundle.id !== confirm.id));
      setMessage({ text: `Removed ${confirm.name}. Rescan to update Effects.` });
      setConfirm(null);
      setPendingScan(true);
    });
  }

  return (
    <dialog
      ref={dialog}
      className="mixer-dialog vst3-library-dialog"
      aria-labelledby="vst3-library-heading"
      onClose={close}
      onCancel={event => { if (saving) event.preventDefault(); }}
    >
      <header className="vst3-library-heading">
        <h2 id="vst3-library-heading">Manage VST3 plug-ins</h2>
        <button type="button" className="mixer-button" disabled={saving} onClick={() => dialog.current.close()}>
          Close
        </button>
      </header>
      <div className="vst3-library-scroll" tabIndex={0} role="region" aria-label="VST3 library list">
        {rows.length ? (
          <LibraryTable rows={rows} online={online} saving={saving} confirmRemoval={setConfirm} />
        ) : (
          <p className="active-audio-card">
            {bundles ? 'No installed VST3 bundles.' : message?.error ? 'Bundle inventory unavailable.' : 'Loading installed bundles…'}
          </p>
        )}
      </div>
      <footer className="vst3-library-footer">
        {message && <p role={message.error ? 'alert' : 'status'}>{message.text}</p>}
        {scanError && <p role="alert">{scanError}</p>}
        {confirm ? (
          <div className="vst3-library-confirm">
            <p>Remove {confirm.name}?</p>
            <div className="settings-actions">
              <button type="button" className="mixer-button" disabled={saving} onClick={() => setConfirm(null)}>
                Cancel
              </button>
              <button type="button" className="mixer-button preset-danger" disabled={saving} onClick={remove}>
                Remove bundle
              </button>
            </div>
          </div>
        ) : null}
        <form onSubmit={submit} hidden={Boolean(confirm)}>
          <label htmlFor="vst3-upload">VST3 binary or ZIP containing one plug-in</label>
          <input
            id="vst3-upload"
            type="file"
            accept=".vst3,.zip"
            disabled={saving}
            onChange={event => setFile(event.target.files[0] ?? null)}
          />
          <p className="active-audio-card">Rescan the catalog while audio continues playing.</p>
          <div className="settings-actions">
            <button type="submit" className="mixer-button" disabled={!file || saving}>Upload &amp; scan</button>
            <button
              type="button"
              className={`mixer-button${pendingScan ? ' preset-primary' : ''}`}
              disabled={saving}
              onClick={apply}
            >
              Rescan catalog
            </button>
          </div>
        </form>
      </footer>
    </dialog>
  );
});
