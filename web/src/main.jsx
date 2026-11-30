import React, { useEffect, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { GainKnob } from './components/GainKnob.jsx';
import { VolumeFader } from './components/VolumeFader.jsx';
import './style.css';

function Channel({ channel, change }) {
  const { id, gain, volume, peak, mute, solo } = channel;
  return (
    <article className="channel">
      <h2>CH {id}</h2>
      <GainKnob value={gain} accessibleLabel={`Gain channel ${id}`}
        onChange={value => change(id, 'gain', value)} />
      <VolumeFader value={volume ?? 1} accessibleLabel={`Volume channel ${id}`}
        disabled={volume === undefined} peak={peak} meterLabel={`Output level channel ${id}`}
        onChange={value => change(id, 'volume', value)} />
      <div className="channel-buttons">
        <button aria-pressed={mute} aria-label={`Mute channel ${id}`}
          onClick={() => change(id, 'mute', !mute)}>M</button>
        <button className="solo-button" aria-pressed={solo ?? false} aria-label={`Solo channel ${id}`}
          disabled={solo === undefined} onClick={() => change(id, 'solo', !solo)}>S</button>
      </div>
    </article>
  );
}

function App() {
  const [data, setData] = useState(null);
  const [error, setError] = useState('');
  const [pending, setPending] = useState({});
  const requests = React.useRef({});

  useEffect(() => {
    let active = true;
    async function refresh() {
      try {
        const response = await fetch('/api/status');
        if (!response.ok) throw Error('Engine offline');
        const status = await response.json();
        if (active) {
          setData(status);
          setError('');
        }
      } catch (err) {
        if (active) {
          setData(null);
          setError(err.message);
        }
      }
    }
    refresh();
    const timer = setInterval(refresh, 350);
    return () => {
      active = false;
      clearInterval(timer);
    };
  }, []);

  async function change(id, key, value) {
    const control = `${id}/${key}`;
    setPending(values => ({ ...values, [control]: value }));
    const queue = requests.current;
    const state = queue[control];
    if (state) {
      state.value = value;
      return;
    }
    const update = { value };
    queue[control] = update;
    try {
      let sent;
      do {
        sent = update.value;
        const response = await fetch(`/api/channels/${control}`, {
          method: 'PUT',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ value: sent }),
        });
        if (!response.ok || !(await response.json()).ok) throw Error('Command failed');
      } while (sent !== update.value);
      setData(status => status && ({
        ...status,
        channels: status.channels.map(channel => channel.id === id ? { ...channel, [key]: sent } : channel),
      }));
    } catch (err) {
      setError(err.message);
    } finally {
      delete queue[control];
      setPending(values => ({ ...values, [control]: undefined }));
    }
  }

  return (
    <main>
      <header><h1>KLANGKERN<span> / ENGINE 0.1</span></h1><p>8 × 8 AUDIO · REALTIME DSP</p></header>
      <aside>{data ? `${data.sampleRate} Hz / ${data.bufferSize} samples / ${data.xruns} XRUNs` : 'OFFLINE'} {error}</aside>
      <section className="mixer-bank" aria-label="Mixer channels">{data?.channels.map(channel => (
        <Channel key={channel.id} change={change} channel={{
          ...channel,
          gain: pending[`${channel.id}/gain`] ?? channel.gain,
          volume: pending[`${channel.id}/volume`] ?? channel.volume,
          mute: pending[`${channel.id}/mute`] ?? channel.mute,
          solo: pending[`${channel.id}/solo`] ?? channel.solo,
        }} />
      ))}</section>
      <footer>Direct monitoring · plugins not yet enabled</footer>
    </main>
  );
}

createRoot(document.getElementById('root')).render(<App />);
