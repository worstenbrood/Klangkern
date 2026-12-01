import React from 'react';
import { GainKnob, RotaryKnob } from '../components/GainKnob.jsx';
import { LevelMeter } from '../components/LevelMeter.jsx';
import { VolumeFader } from '../components/VolumeFader.jsx';

const eqBands = ['High', 'Mid', 'Low'];
const eqDragSensitivity = { normal: 0.05, fine: 0.01 };

function InputChannel({ channel, change }) {
  const { id, gain, inputPeak } = channel;
  return (
    <article className="channel">
      <h3>IN {id}</h3>
      <GainKnob value={gain} accessibleLabel={`Gain input ${id}`}
        onChange={value => change(id, 'gain', value)} />
      <LevelMeter peak={inputPeak} horizontal accessibleLabel={`Input level channel ${id}`} />
    </article>
  );
}

function OutputChannel({ channel, change }) {
  const { id, volume, peak, mute, solo } = channel;
  return (
    <article className="channel">
      <h3>OUT {id}</h3>
      <div className="channel-eq" role="group" aria-label={`Equalizer output ${id}`}>
        {eqBands.map(label => {
          const band = label.toLowerCase();
          const value = channel[band];
          return <RotaryKnob key={band} label={label} accessibleLabel={`${label} EQ output ${id}`}
            value={value ?? 0} disabled={value === undefined} min={-12} max={12} step={0.1} reset={0}
            formatValue={next => `${next > 0 ? '+' : ''}${next.toFixed(1)}`}
            dragSensitivity={eqDragSensitivity}
            resetHint="Drag up or down. Hold Shift for finer adjustment. Double-click to reset to 0 dB."
            onChange={next => change(id, band, next)} />;
        })}
      </div>
      <VolumeFader value={volume ?? 1} accessibleLabel={`Volume output ${id}`}
        disabled={volume === undefined} peak={peak} meterLabel={`Output level channel ${id}`}
        onChange={value => change(id, 'volume', value)} />
      <div className="channel-buttons">
        <button className="mixer-button" aria-pressed={mute} aria-label={`Mute channel ${id}`}
          onClick={() => change(id, 'mute', !mute)}>M</button>
        <button className="mixer-button solo-button" aria-pressed={solo ?? false} aria-label={`Solo channel ${id}`}
          disabled={solo === undefined} onClick={() => change(id, 'solo', !solo)}>S</button>
      </div>
    </article>
  );
}

export default function MixerView({ data, inputs, outputs, change }) {
  if (!data) return null;
  const channelColumns = Math.max(inputs.length, outputs.length);
  return (
    <div className="mixer-banks" style={{ '--mixer-columns': channelColumns }}>
      {inputs.length > 0 && <section className="mixer-section" aria-label="Inputs">
        <div className="mixer-bank" style={{ '--bank-channels': inputs.length }}>
          {inputs.map(channel => <InputChannel key={channel.id} channel={channel} change={change} />)}
        </div>
      </section>}
      {outputs.length > 0 && <section className="mixer-section" aria-label="Outputs">
        <div className="mixer-bank" style={{ '--bank-channels': outputs.length }}>
          {outputs.map(channel => <OutputChannel key={channel.id} channel={channel} change={change} />)}
        </div>
      </section>}
    </div>
  );
}
