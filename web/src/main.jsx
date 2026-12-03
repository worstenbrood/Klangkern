import React, { Suspense, useEffect, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { ResourceMeters } from './components/meters/ResourceMeters.jsx';
import { applyRackDelta } from './components/effects/rackStatus.js';
import { PatchToggle } from './components/patchbay/PatchToggle.jsx';
import { RackIconButton } from './components/effects/RackIconButton.jsx';
import { tabs, useNavigation } from './app/navigation.js';
import './style.css';

const connectionLabels = {
  connecting: 'Connecting',
  online: 'Engine online',
  offline: 'Engine offline',
  reconnecting: 'Reconnecting',
};
const PresetDialog = React.lazy(() => import('./components/presets/Presets.jsx').then(module => ({ default: module.PresetDialog })));
const stereoMixerPreference = 'klangkern.stereoMixer';
const workerStatusPath = '/status';

function storedStereoMixer() {
  try { return localStorage.getItem(stereoMixerPreference) === 'true'; }
  catch { return false; }
}

function audioStatus({ sampleRate, bufferSize, captureBits, playbackBits, xruns }) {
  const bits = captureBits && playbackBits && captureBits !== playbackBits
    ? `${captureBits}-bit IN / ${playbackBits}-bit OUT`
    : (captureBits || playbackBits) && `${captureBits || playbackBits}-bit`;
  return [`${sampleRate / 1000} kHz`, bits, `${bufferSize} samples`, `${xruns} XRUNs`].filter(Boolean).join(' / ');
}

class ViewLoadBoundary extends React.Component {
  state = { failed: false };

  static getDerivedStateFromError() { return { failed: true }; }

  render() {
    if (!this.state.failed) return this.props.children;
    return <p className="mixer-error" role="alert">
      Could not open this view.{' '}
      <button type="button" className="mixer-button" onClick={() => window.location.reload()}>Reload</button>
    </p>;
  }
}

function App() {
  const { path, tab, View, navigate, followLink } = useNavigation();
  const [data, setData] = useState(null);
  const [configuration, setConfiguration] = useState(null);
  const [error, setError] = useState('');
  const [connectionStatus, setConnectionStatus] = useState('connecting');
  const [pending, setPending] = useState({});
  const [rackBusy, setRackBusy] = useState(false);
  const [patchToolbar, setPatchToolbar] = useState(null);
  const [effectToolbar, setEffectToolbar] = useState(null);
  const [savePresetOpen, setSavePresetOpen] = useState(false);
  const [savedPreset, setSavedPreset] = useState(null);
  const [effectType, setEffectType] = useState('internal');
  const [stereoMixer, setStereoMixer] = useState(storedStereoMixer);
  const requests = React.useRef({});
  const statusSocket = React.useRef(null);
  const wantsWorkers = React.useRef(false);
  const [workerStatus, setWorkerStatus] = useState(undefined);

  function changeStereoMixer(enabled) {
    setStereoMixer(enabled);
    try { localStorage.setItem(stereoMixerPreference, String(enabled)); }
    catch { /* The preference still applies for this session. */ }
  }

  useEffect(() => {
    let active = true;
    let retry;
    let socket;
    const url = new URL('/api/status/ws', window.location.href);
    url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
    url.searchParams.set('configuration', '1');
    url.searchParams.set('delta', '1');
    url.searchParams.set('rackDelta', '1');

    function connect() {
      let status = null;
      socket = new WebSocket(url);
      statusSocket.current = socket;
      socket.onopen = () => {
        if (active && wantsWorkers.current) socket.send(JSON.stringify({ workerStatus: true }));
      };
      socket.onmessage = event => {
        if (!active) return;
        const message = JSON.parse(event.data);
        if (message && Object.hasOwn(message, 'workerStatus')) {
          if (wantsWorkers.current) setWorkerStatus(message.workerStatus);
          return;
        }
        const previousServerRackRevision = status?.effectRack?.revision;
        if (message?.delta) {
          if (!status) return;
          status = { ...status, ...message.delta };
          if (message.rackDelta && status.effectRack) {
            status.effectRack = applyRackDelta(status.effectRack, message.rackDelta);
          }
          if (message.channelChanges) {
            const changes = new Map(message.channelChanges.map(channel => [channel.id, channel]));
            status.channels = status.channels.map(channel => changes.has(channel.id)
              ? { ...channel, ...changes.get(channel.id) } : channel);
          }
        } else {
          status = message;
        }
        const snapshot = status?.channels ? status : null;
        setData(previous => {
          if (message?.delta && snapshot && snapshot.effectRack?.revision >= previousServerRackRevision
            && previous?.deviceProfile === snapshot.deviceProfile
            && previous?.effectRack?.revision > snapshot.effectRack?.revision) {
            return { ...snapshot, effectRack: previous.effectRack };
          }
          return snapshot;
        });
        setConfiguration(status?.configuration ?? null);
        setConnectionStatus(status?.channels ? 'online' : 'offline');
      };
      socket.onclose = () => {
        if (!active) return;
        setData(null);
        setConfiguration(null);
        setWorkerStatus(undefined);
        setConnectionStatus('reconnecting');
        retry = setTimeout(connect, 1000);
      };
    }
    connect();
    return () => {
      active = false;
      clearTimeout(retry);
      statusSocket.current = null;
      socket.close();
    };
  }, []);

  useEffect(() => {
    function updateSubscription() {
      const enabled = path === workerStatusPath && !document.hidden;
      if (enabled === wantsWorkers.current) return;
      wantsWorkers.current = enabled;
      if (!enabled) setWorkerStatus(undefined);
      const socket = statusSocket.current;
      if (socket?.readyState === WebSocket.OPEN) {
        socket.send(JSON.stringify({ workerStatus: enabled }));
      }
    }
    updateSubscription();
    document.addEventListener('visibilitychange', updateSubscription);
    return () => document.removeEventListener('visibilitychange', updateSubscription);
  }, [path]);

  async function change(id, key, value) {
    const control = `${id}/${key}`;
    setError('');
    setPending(values => ({ ...values, [control]: value }));
    const queue = requests.current;
    const state = queue[control];
    if (state) {
      state.value = value;
      return false;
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
        if (response.status === 409 && (key === 'source' || key === 'capturePort' || key === 'playbackPort')) {
          const problem = await response.json();
          throw Error(problem.detail ?? 'Could not change output routing.');
        }
        if (!response.ok || !(await response.json()).ok) throw Error('Command failed');
      } while (sent !== update.value);
      setData(status => status && ({
        ...status,
        channels: status.channels.map(channel => channel.id === id ? { ...channel, [key]: sent } : channel),
      }));
      return true;
    } catch (err) {
      setError(err.message);
      return false;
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
    capturePort: pending[`${channel.id}/capturePort`] ?? channel.capturePort,
    playbackPort: pending[`${channel.id}/playbackPort`] ?? channel.playbackPort,
    high: pending[`${channel.id}/high`] ?? channel.high,
    mid: pending[`${channel.id}/mid`] ?? channel.mid,
    low: pending[`${channel.id}/low`] ?? channel.low,
  }));
  const inputs = channels?.slice(0, data.capturePorts?.length ?? channels.length) ?? [];
  const outputs = channels?.slice(0, data.playbackPorts?.length ?? channels.length) ?? [];
  const patchOpen = tab?.patch === path;

  const deviceProfile = data?.deviceProfile;
  const saveRack = React.useCallback(async (rack, { background = false } = {}) => {
    if (!background) setRackBusy(true);
    setError('');
    try {
      const response = await fetch('/api/effects/rack', {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(rack),
      });
      const result = await response.json();
      if (!response.ok || !result.ok) throw Error(result.detail ?? 'Could not change effects rack.');
      const saved = { ...rack, revision: result.revision };
      setData(status => status?.deviceProfile === deviceProfile && status?.effectRack?.revision === rack.revision
        ? { ...status, effectRack: saved } : status);
      return saved;
    } catch (err) {
      setError(err.message);
    } finally {
      if (!background) setRackBusy(false);
    }
  }, [deviceProfile]);

  function navigateTabs(event) {
    if (event.target.getAttribute('role') !== 'tab') return;
    if (event.key === ' ') {
      event.preventDefault();
      event.target.closest('a')?.click();
      return;
    }
    if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) return;
    event.preventDefault();
    const next = event.key === 'Home' ? tabs[0]
      : event.key === 'End' ? tabs[tabs.length - 1]
      : tabs[(tabs.indexOf(tab) + (event.key === 'ArrowRight' ? 1 : -1) + tabs.length) % tabs.length];
    navigate(next.path);
    event.currentTarget.querySelector(`#tab-${next.label}`).focus();
  }

  return (
    <main>
      <div className={path === '/effects' ? 'effects-sticky-header' : undefined}>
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
          <ResourceMeters cpu={data?.cpuLoadPercent} memory={data?.memoryUsage} />
        </header>
        {savePresetOpen && <ViewLoadBoundary>
          <Suspense fallback={<p className="view-loading" role="status">Loading preset editor…</p>}>
            <PresetDialog close={() => setSavePresetOpen(false)} complete={setSavedPreset} stereoMixer={stereoMixer} />
          </Suspense>
        </ViewLoadBoundary>}
        {savedPreset && <p className="preset-feedback" role="status">Saved {savedPreset.name}.</p>}
        {error && <p className="mixer-error" role="alert">{error}</p>}
        <div className="mixer-tab-bar">
          <div className="mixer-tabs" role="tablist" aria-label="Klangkern views" onKeyDown={navigateTabs}>
            {tabs.map(item => (
              <React.Fragment key={item.path}>
                <a href={item.path} id={`tab-${item.label}`} className="mixer-button mixer-link mixer-tab" role="tab"
                  aria-selected={tab === item} aria-controls={`panel-${item.label}`} tabIndex={tab === item || (!tab && item === tabs[0]) ? 0 : -1}
                  onClick={event => followLink(event, item.path)}>{item.label}</a>
                {tab === item && item.patch && <PatchToggle shown={patchOpen} backLabel={item.backLabel}
                  href={patchOpen ? item.path : item.patch} followLink={followLink} />}
              </React.Fragment>
            ))}
          </div>
          <RackIconButton className="mixer-button stereo-mixer-toggle"
            label="Stereomixer" aria-pressed={stereoMixer}
            title={stereoMixer ? 'Switch to mono mixer' : 'Switch to stereo mixer'}
            path="M7 4v16M17 4v16M4 8h6v4H4zM14 12h6v4h-6z"
            onClick={() => changeStereoMixer(!stereoMixer)} />
          <RackIconButton className="mixer-button preset-primary tab-preset-save" label="Save preset" aria-haspopup="dialog"
            path="M4 3h13l4 4v14H3V3h1zm3 0v6h10V3M7 21v-8h10v8M14 5v2"
            onClick={() => { setSavedPreset(null); setSavePresetOpen(true); }} />
        </div>
        {path === '/effects' && <div ref={setEffectToolbar} className="effects-sticky-toolbar" />}
      </div>
      {tabs.map(item => (
        <div key={item.path} id={`panel-${item.label}`} role="tabpanel"
          aria-labelledby={`tab-${item.label}`} hidden={tab !== item}>
          {tab === item && <>
            {patchOpen && (
              <div className="mixer-toolbar" ref={setPatchToolbar}>
                {item.label === 'Effects' && data?.effectRack && data?.effectPlugins && (
                  <p className="patch-toolbar-help">Connect a source jack or an effect OUT to any effect IN or mixer OUT. Drag between jacks or click the source, then the destination. Double-click a cable to unplug it.</p>
                )}
              </div>
            )}
            <ViewLoadBoundary key={path}>
              <Suspense fallback={<p className="view-loading" role="status">Loading {patchOpen ? 'patchbay' : item.label.toLowerCase()}…</p>}>
                <View data={data} inputs={inputs} outputs={outputs} change={change} rackBusy={rackBusy}
                  saveRack={saveRack} effectType={effectType} setEffectType={setEffectType} effectToolbar={effectToolbar}
                  hiddenEffectKinds={configuration?.hiddenWindowsVst3Kinds}
                  effectRackLimit={configuration?.effectRackLimit}
                  revision={item.label === 'Settings' ? configuration?.audio : configuration?.presets}
                  workerStatus={workerStatus}
                  runtime={configuration?.runtime} patchToolbar={patchToolbar} savedPreset={savedPreset}
                  stereoMixer={stereoMixer} changeStereoMixer={changeStereoMixer} />
              </Suspense>
            </ViewLoadBoundary>
          </>}
        </div>
      ))}
      {!View && <p className="mixer-error" role="alert">Page not found.</p>}
    </main>
  );
}

createRoot(document.getElementById('root')).render(<App />);
