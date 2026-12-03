import React from 'react';
import { GainKnob, RotaryKnob } from '../components/controls/GainKnob.jsx';
import { LevelMeter } from '../components/controls/LevelMeter.jsx';
import { VolumeFader } from '../components/controls/VolumeFader.jsx';
import { channelPairLabel, groupMixerChannels, stereoSide } from '../audio/mixerChannels.js';

const eqBands = ['High', 'Mid', 'Low'];
const eqDragSensitivity = { normal: 0.05, fine: 0.01 };

function InputChannel({ channels, change }) {
  const label = channelPairLabel(channels);
  const stereo = channels.length === 2;
  return (
    <article className="channel">
      <h3>IN {label}</h3>
      <GainKnob value={channels[0].gain} accessibleLabel={`Gain input ${label}`}
        onChange={value => channels.forEach(({ id }) => change(id, 'gain', value))} />
      <div className="input-meter-stack">
        {channels.map(({ id, inputPeak }, index) => (
          <div className="input-meter-side" key={id}>
            {stereo && <span aria-hidden="true">{stereoSide(index)}</span>}
            <LevelMeter peak={inputPeak} horizontal accessibleLabel={`Input level channel ${id}`} />
          </div>
        ))}
      </div>
    </article>
  );
}

function OutputChannel({ channels, change }) {
  const label = channelPairLabel(channels);
  const [channel] = channels;
  const { volume } = channel;
  const mute = channels.every(member => member.mute);
  const solo = channels.every(member => member.solo);
  const update = (key, value) => channels.forEach(({ id }) => change(id, key, value));
  return (
    <article className="channel">
      <h3>OUT {label}</h3>
      <div className="channel-eq" role="group" aria-label={`Equalizer output ${label}`}>
        {eqBands.map(bandLabel => {
          const band = bandLabel.toLowerCase();
          const value = channel[band];
          return <RotaryKnob key={band} label={bandLabel} accessibleLabel={`${bandLabel} EQ output ${label}`}
            value={value ?? 0} disabled={value === undefined} min={-12} max={12} step={0.1} reset={0}
            formatValue={next => `${next > 0 ? '+' : ''}${next.toFixed(1)}`}
            dragSensitivity={eqDragSensitivity}
            resetHint="Drag up or down. Hold Shift for finer adjustment. Double-click to reset to 0 dB."
            onChange={next => update(band, next)} />;
        })}
      </div>
      <VolumeFader value={volume ?? 1} accessibleLabel={`Volume output ${label}`}
        disabled={volume === undefined} meters={channels.map(({ id, peak }, index) => ({
          id, peak, label: channels.length === 2 ? stereoSide(index) : 'OUT',
        }))}
        onChange={value => update('volume', value)} />
      <div className="channel-buttons">
        <button className="mixer-button" aria-pressed={mute} aria-label={`Mute channel ${label}`}
          onClick={() => update('mute', !mute)}>M</button>
        <button className="mixer-button solo-button" aria-pressed={solo} aria-label={`Solo channel ${label}`}
          disabled={channels.some(member => member.solo === undefined)} onClick={() => update('solo', !solo)}>S</button>
      </div>
    </article>
  );
}

export default function MixerView({ data, inputs, outputs, change, stereoMixer }) {
  if (!data) return null;
  const inputGroups = groupMixerChannels(inputs, stereoMixer);
  const outputGroups = groupMixerChannels(outputs, stereoMixer);
  const channelColumns = Math.max(inputGroups.length, outputGroups.length);
  return (
    <div className="mixer-banks" data-stereo={stereoMixer || undefined} style={{ '--mixer-columns': channelColumns }}>
      {inputs.length > 0 && <section className="mixer-section" aria-label="Inputs">
        <div className="mixer-bank" style={{ '--bank-channels': inputGroups.length }}>
          {inputGroups.map(channels => <InputChannel key={channelPairLabel(channels)} channels={channels} change={change} />)}
        </div>
      </section>}
      {outputs.length > 0 && <section className="mixer-section" aria-label="Outputs">
        <div className="mixer-bank" style={{ '--bank-channels': outputGroups.length }}>
          {outputGroups.map(channels => <OutputChannel key={channelPairLabel(channels)} channels={channels} change={change} />)}
        </div>
      </section>}
    </div>
  );
}
