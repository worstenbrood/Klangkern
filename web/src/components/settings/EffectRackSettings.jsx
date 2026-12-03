import React, { useState } from 'react';

const effectRackSettingsUrl = '/api/settings/effects/rack';

export function EffectRackSettings({ settings, saving, setSaving, update }) {
  const [draft, setDraft] = useState(null);
  const [message, setMessage] = useState(null);
  const current = settings?.effectRackLimit;
  const capacity = settings?.effectRackCapacity ?? 0;
  const limit = draft ?? current;

  async function save(event) {
    event.preventDefault();
    setSaving(true);
    setMessage(null);
    try {
      const response = await fetch(effectRackSettingsUrl, {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ limit }),
      });
      const result = await response.json().catch(() => null);
      if (!response.ok) throw Error(result?.detail ?? 'Could not save the effects rack limit.');
      update(result);
      setDraft(null);
      setMessage({ text: 'Effects rack limit saved.' });
    } catch (error) {
      setMessage({ text: error.message, error: true });
    } finally {
      setSaving(false);
    }
  }

  return (
    <form onSubmit={save} aria-labelledby="effect-rack-settings-heading">
      <h2 id="effect-rack-settings-heading">Effects rack</h2>
      <label htmlFor="effect-rack-limit">Maximum loaded effects</label>
      <select id="effect-rack-limit" value={limit ?? ''} disabled={!capacity || saving}
        aria-describedby="effect-rack-limit-hint" onChange={event => setDraft(Number(event.target.value))}>
        {Array.from({ length: capacity }, (_, index) => index + 1).map(value =>
          <option value={value} key={value}>{value}</option>)}
      </select>
      <p className="active-audio-card" id="effect-rack-limit-hint">
        Bypassed effects count toward the limit. Lowering it keeps effects already in the rack.
      </p>
      {message && <p role={message.error ? 'alert' : 'status'}>{message.text}</p>}
      <div className="settings-actions">
        <button type="submit" className="mixer-button" disabled={!capacity || saving || limit === current}>Save</button>
      </div>
    </form>
  );
}
