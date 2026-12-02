import React, { useState } from 'react';
import { defaultVstViewSettings, rateOptions, readVstViewSettings, scaleOptions, storeVstViewSettings } from '../../vstViewSettings.js';

const fields = [
  { key: 'frameRate', label: 'Preview frame rate', choices: rateOptions, unit: ' fps' },
  { key: 'pointerRate', label: 'Pointer update rate', choices: rateOptions, unit: ' Hz' },
  { key: 'scale', label: 'Maximum preview width', choices: scaleOptions, unit: '%' },
];

export function VstViewSettings() {
  const [settings, setSettings] = useState(readVstViewSettings);
  const [feedback, setFeedback] = useState('');

  function save(next) {
    if (storeVstViewSettings(next)) {
      setSettings(next);
      setFeedback('');
    } else {
      setFeedback('This browser blocked saving VST view settings.');
    }
  }

  return (
    <form className="vst-view-settings" aria-labelledby="vst-view-settings-heading" onSubmit={event => event.preventDefault()}>
      <h2 id="vst-view-settings-heading">VST view</h2>
      <p>These preferences are saved in this browser.</p>
      {fields.map(({ key, label, choices, unit }) => (
        <React.Fragment key={key}>
          <label htmlFor={`vst-view-${key}`}>{label}</label>
          <select id={`vst-view-${key}`} value={settings[key]}
            disabled={key === 'pointerRate' && !settings.interactive}
            onChange={event => save({ ...settings, [key]: Number(event.target.value) })}>
            {choices.map(value => <option key={value} value={value}>{value}{unit}</option>)}
          </select>
        </React.Fragment>
      ))}
      <label className="vst-view-checkbox">
        <input type="checkbox" checked={settings.interactive}
          onChange={event => save({ ...settings, interactive: event.target.checked })} />
        Allow mouse and touch input
      </label>
      <label className="vst-view-checkbox">
        <input type="checkbox" disabled={!settings.interactive} checked={settings.wheel}
          onChange={event => save({ ...settings, wheel: event.target.checked })} />
        Send scroll wheel to the editor
      </label>
      {feedback && <p role="status">{feedback}</p>}
      <div className="settings-actions">
        <button type="button" className="mixer-button" onClick={() => save(defaultVstViewSettings)}>Reset defaults</button>
      </div>
    </form>
  );
}
