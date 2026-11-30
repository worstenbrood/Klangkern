import React, { useEffect, useRef, useState } from 'react';

const settingsUrl = '/api/settings/audio';

export function AudioSettings({ onClose }) {
  const dialog = useRef(null);
  const [settings, setSettings] = useState(null);
  const [choice, setChoice] = useState(null);
  const [feedback, setFeedback] = useState('');
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    dialog.current.showModal();
    const lifetime = new AbortController();
    async function refresh() {
      try {
        const response = await fetch(settingsUrl, { signal: lifetime.signal });
        if (!response.ok) throw Error('Could not read audio settings.');
        setSettings(await response.json());
      } catch (error) {
        if (!lifetime.signal.aborted) setFeedback(error.message);
      }
    }
    refresh();
    const timer = setInterval(refresh, 1000);
    return () => {
      lifetime.abort();
      clearInterval(timer);
    };
  }, []);

  const selected = choice ?? settings?.selected ?? '';
  async function save(event) {
    event.preventDefault();
    setSaving(true);
    setFeedback('');
    try {
      const response = await fetch(settingsUrl, {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ id: selected }),
      });
      if (!response.ok) throw Error('Could not save this audio device.');
      setSettings(current => ({ ...current, selected }));
      setChoice(null);
      setFeedback('Saved. The mixer updates when the audio device is ready.');
    } catch (error) {
      setFeedback(error.message);
    } finally {
      setSaving(false);
    }
  }

  return (
    <dialog ref={dialog} className="audio-settings" aria-labelledby="audio-settings-heading" onClose={onClose}>
      <form onSubmit={save}>
        <h2 id="audio-settings-heading">Audio settings</h2>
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
        {settings?.runtime?.active && (
          <p>Active: {settings.devices.find(device => device.id === settings.runtime.active)?.label ?? settings.runtime.active}</p>
        )}
        {settings?.runtime?.error && <p role="alert">{settings.runtime.error}</p>}
        {feedback && <p role="status">{feedback}</p>}
        <div className="settings-actions">
          <button type="button" className="mixer-button" onClick={() => dialog.current.close()}>Close</button>
          <button type="submit" className="mixer-button"
            disabled={saving || !settings?.devices.some(device => device.id === selected)}>Save</button>
        </div>
      </form>
    </dialog>
  );
}
