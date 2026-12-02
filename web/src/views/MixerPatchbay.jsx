import React from 'react';
import { Patchbay } from '../components/patchbay/Patchbay.jsx';

export default function MixerPatchbay({ data, inputs, outputs, change, patchToolbar, stereoMixer, saveRack, rackBusy }) {
  return data && <Patchbay key={stereoMixer ? 'stereo' : 'mono'} stereoMixer={stereoMixer}
    inputs={inputs} outputs={outputs} capturePorts={data.capturePorts}
    playbackPorts={data.playbackPorts} change={change} patchToolbar={patchToolbar}
    rack={data.effectRack} saveRack={saveRack} rackBusy={rackBusy} />;
}
