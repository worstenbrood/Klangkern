import React, { useEffect, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { CpuLoad } from './components/CpuLoad.jsx';
import { GainKnob } from './components/GainKnob.jsx';
import { LevelMeter } from './components/LevelMeter.jsx';
import { Patchbay } from './components/Patchbay.jsx';
import { VolumeFader } from './components/VolumeFader.jsx';
import './style.css';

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

function App() {
  const [data, setData] = useState(null);
  const [error, setError] = useState('');
  const [connectionStatus, setConnectionStatus] = useState('Connecting');
  const [pending, setPending] = useState({});
  const [showPatch, setShowPatch] = useState(false);
  const requests = React.useRef({});

  useEffect(() => {
    let active = true;
    let retry;
    let socket;
    const url = new URL('/api/status/ws', window.location.href);
    url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';

    function connect() {
      socket = new WebSocket(url);
      socket.onmessage = event => {
        if (!active) return;
        const status = JSON.parse(event.data);
        setData(status);
        setConnectionStatus(status ? '' : 'Engine offline');
      };
      socket.onclose = () => {
        if (!active) return;
        setData(null);
        setConnectionStatus('Reconnecting');
        retry = setTimeout(connect, 1000);
      };
    }
    connect();
    return () => {
      active = false;
      clearTimeout(retry);
      socket.close();
    };
  }, []);

  async function change(id, key, value) {
    const control = `${id}/${key}`;
    setError('');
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
        if (response.status === 409 && key === 'source') throw Error('Mute the output before re-patching.');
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

  const channels = data?.channels.map(channel => ({
    ...channel,
    gain: pending[`${channel.id}/gain`] ?? channel.gain,
    volume: pending[`${channel.id}/volume`] ?? channel.volume,
    mute: pending[`${channel.id}/mute`] ?? channel.mute,
    solo: pending[`${channel.id}/solo`] ?? channel.solo,
    source: pending[`${channel.id}/source`] ?? channel.source,
  }));

  return (
    <main>
      <header className="mixer-header">
        <div>
          <h1>KLANGKERN<span> / ENGINE 0.1</span></h1>
          <p>8 × 8 AUDIO · REALTIME DSP</p>
        </div>
        <CpuLoad percent={data?.cpuLoadPercent} />
      </header>
      <aside className="mixer-toolbar">
        <span>{data ? `${data.sampleRate} Hz / ${data.bufferSize} samples / ${data.xruns} XRUNs` : connectionStatus} {error}</span>
        <button type="button" className="mixer-button patch-toggle" aria-pressed={showPatch}
          onClick={() => setShowPatch(current => !current)}>
          {showPatch ? 'Back to mixer' : 'Patch'}
        </button>
      </aside>
      {channels && (showPatch ? <Patchbay channels={channels} change={change} /> : (
        <>
          <section className="mixer-section" aria-labelledby="inputs-heading">
            <h2 id="inputs-heading">Inputs</h2>
            <div className="mixer-bank">
              {channels.map(channel => <InputChannel key={channel.id} channel={channel} change={change} />)}
            </div>
          </section>
          <section className="mixer-section" aria-labelledby="outputs-heading">
            <h2 id="outputs-heading">Outputs</h2>
            <div className="mixer-bank">
              {channels.map(channel => <OutputChannel key={channel.id} channel={channel} change={change} />)}
            </div>
          </section>
        </>
      ))}
      <footer>Direct monitoring · plugins not yet enabled</footer>
    </main>
  );
}

createRoot(document.getElementById('root')).render(<App />);
