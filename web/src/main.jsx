import React, { useEffect, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { CpuLoad } from './components/CpuLoad.jsx';
import { EffectsRack } from './components/EffectsRack.jsx';
import { EffectRackPanel } from './components/EffectRackPanel.jsx';
import { AudioSettings } from './components/AudioSettings.jsx';
import { GainKnob, RotaryKnob } from './components/GainKnob.jsx';
import { LevelMeter } from './components/LevelMeter.jsx';
import { Patchbay } from './components/Patchbay.jsx';
import { PatchToggle } from './components/PatchToggle.jsx';
import { Presets } from './components/Presets.jsx';
import { VolumeFader } from './components/VolumeFader.jsx';
import './style.css';

const eqBands = ['High', 'Mid', 'Low'];
const eqDragSensitivity = { normal: 0.05, fine: 0.01 };
const tabs = ['Mixer', 'Effects', 'Settings', 'Presets'];
const connectionLabels = {
  connecting: 'Connecting',
  online: 'Engine online',
  offline: 'Engine offline',
  reconnecting: 'Reconnecting',
};

function audioStatus({ sampleRate, bufferSize, captureBits, playbackBits, xruns }) {
  const bits = captureBits && playbackBits && captureBits !== playbackBits
    ? `${captureBits}-bit IN / ${playbackBits}-bit OUT`
    : (captureBits || playbackBits) && `${captureBits || playbackBits}-bit`;
  return [`${sampleRate / 1000} kHz`, bits, `${bufferSize} samples`, `${xruns} XRUNs`].filter(Boolean).join(' / ');
}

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

function App() {
  const [data, setData] = useState(null);
  const [configuration, setConfiguration] = useState(null);
  const [error, setError] = useState('');
  const [connectionStatus, setConnectionStatus] = useState('connecting');
  const [pending, setPending] = useState({});
  const [showPatch, setShowPatch] = useState(false);
  const [showEffectsPatch, setShowEffectsPatch] = useState(false);
  const [rackBusy, setRackBusy] = useState(false);
  const [activeTab, setActiveTab] = useState('Mixer');
  const requests = React.useRef({});

  useEffect(() => {
    let active = true;
    let retry;
    let socket;
    const url = new URL('/api/status/ws', window.location.href);
    url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
    url.searchParams.set('configuration', '1');

    function connect() {
      socket = new WebSocket(url);
      socket.onmessage = event => {
        if (!active) return;
        const status = JSON.parse(event.data);
        setData(status?.channels ? status : null);
        setConfiguration(status?.configuration ?? null);
        setConnectionStatus(status?.channels ? 'online' : 'offline');
      };
      socket.onclose = () => {
        if (!active) return;
        setData(null);
        setConfiguration(null);
        setConnectionStatus('reconnecting');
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
        if (response.status === 409 && (key === 'source' || key === 'effect' || key === 'effectDrive'
          || key === 'capturePort' || key === 'playbackPort')) {
          const problem = await response.json();
          throw Error(problem.detail ?? 'Could not change output routing.');
        }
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
    effect: pending[`${channel.id}/effect`] ?? channel.effect,
    effectDrive: pending[`${channel.id}/effectDrive`] ?? channel.effectDrive,
    capturePort: pending[`${channel.id}/capturePort`] ?? channel.capturePort,
    playbackPort: pending[`${channel.id}/playbackPort`] ?? channel.playbackPort,
    high: pending[`${channel.id}/high`] ?? channel.high,
    mid: pending[`${channel.id}/mid`] ?? channel.mid,
    low: pending[`${channel.id}/low`] ?? channel.low,
  }));
  const inputs = channels?.slice(0, data.capturePorts?.length ?? channels.length);
  const outputs = channels?.slice(0, data.playbackPorts?.length ?? channels.length);

  async function saveRack(rack) {
    setRackBusy(true);
    setError('');
    try {
      const response = await fetch('/api/effects/rack', {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(rack),
      });
      const result = await response.json();
      if (!response.ok || !result.ok) throw Error(result.detail ?? 'Could not change effects rack.');
      setData(status => status?.deviceProfile === data.deviceProfile && status?.effectRack?.revision === rack.revision
        ? { ...status, effectRack: { ...rack, revision: result.revision } } : status);
    } catch (err) {
      setError(err.message);
    } finally {
      setRackBusy(false);
    }
  }

  function navigateTabs(event) {
    if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) return;
    event.preventDefault();
    const next = event.key === 'Home' ? tabs[0]
      : event.key === 'End' ? tabs[tabs.length - 1]
      : tabs[(tabs.indexOf(activeTab) + (event.key === 'ArrowRight' ? 1 : -1) + tabs.length) % tabs.length];
    setActiveTab(next);
    event.currentTarget.querySelector(`#tab-${next}`).focus();
  }

  return (
    <main>
      <header className="mixer-header">
        <div className="mixer-heading">
          <h1>KLANGKERN{' '}<span className="build-version">/ ENGINE {__BUILD_VERSION__}</span></h1>
          <div className="mixer-description">
            <p>{channels ? `${inputs.length} IN × ${outputs.length} OUT` : 'AUDIO'} · REALTIME DSP</p>
            <p className="audio-status">
              <span className="connection-dot" data-state={connectionStatus} title={connectionLabels[connectionStatus]}
                role={data ? 'img' : undefined} aria-label={data ? connectionLabels[connectionStatus] : undefined}
                aria-hidden={!data} />
              <span>{data ? audioStatus(data) : connectionLabels[connectionStatus]}</span>
            </p>
          </div>
        </div>
        <CpuLoad percent={data?.cpuLoadPercent} />
      </header>
      {error && <p className="mixer-error" role="alert">{error}</p>}
      <div className="mixer-tabs" role="tablist" aria-label="Klangkern views" onKeyDown={navigateTabs}>
        {tabs.map(tab => (
          <button key={tab} type="button" id={`tab-${tab}`} className="mixer-button mixer-tab" role="tab"
            aria-selected={activeTab === tab} aria-controls={`panel-${tab}`} tabIndex={activeTab === tab ? 0 : -1}
            onClick={() => setActiveTab(tab)}>{tab}</button>
        ))}
      </div>
      <div id="panel-Settings" role="tabpanel" aria-labelledby="tab-Settings" hidden={activeTab !== 'Settings'}>
        {activeTab === 'Settings' && <AudioSettings revision={configuration?.audio} runtime={configuration?.runtime} />}
      </div>
      <div id="panel-Presets" role="tabpanel" aria-labelledby="tab-Presets" hidden={activeTab !== 'Presets'}>
        {activeTab === 'Presets' && <Presets revision={configuration?.presets} />}
      </div>
      <div id="panel-Effects" role="tabpanel" aria-labelledby="tab-Effects" hidden={activeTab !== 'Effects'}>
        <div className="mixer-toolbar">
          <PatchToggle shown={showEffectsPatch} backLabel="Back to effects rack"
            onToggle={() => setShowEffectsPatch(current => !current)} />
        </div>
        {activeTab === 'Effects' && channels && (data.effectRack && data.effectPlugins ? (
          <>
            <EffectRackPanel key={data.deviceProfile} rack={data.effectRack} plugins={data.effectPlugins}
              vst3AvailableKinds={data.vst3AvailableKinds ?? []} vst3UnavailableSlots={data.vst3UnavailableSlots ?? []}
              patch={showEffectsPatch}
              inputs={inputs} outputs={outputs} change={change} save={saveRack} busy={rackBusy} />
            {!showEffectsPatch && outputs.length > 0 && (
              <details><summary>Mixer output effects</summary><EffectsRack outputs={outputs} change={change} /></details>
            )}
          </>
        ) : showEffectsPatch ? <Patchbay effects inputs={inputs} outputs={outputs} change={change} />
          : <EffectsRack outputs={outputs} change={change} />)}
      </div>
      <div id="panel-Mixer" role="tabpanel" aria-labelledby="tab-Mixer" hidden={activeTab !== 'Mixer'}>
        <div className="mixer-toolbar">
          <PatchToggle shown={showPatch} onToggle={() => setShowPatch(current => !current)} />
        </div>
        {channels && (showPatch ? <Patchbay inputs={inputs} outputs={outputs} capturePorts={data.capturePorts}
          playbackPorts={data.playbackPorts} change={change} /> : (
          <div className="mixer-banks">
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
        ))}
      </div>
    </main>
  );
}

createRoot(document.getElementById('root')).render(<App />);
