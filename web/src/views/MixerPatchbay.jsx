import React from 'react';
import { Patchbay } from '../components/Patchbay.jsx';

export default function MixerPatchbay({ data, inputs, outputs, change, patchToolbar, stereoMixer }) {
  return data && <Patchbay key={stereoMixer ? 'stereo' : 'mono'} stereoMixer={stereoMixer}
    inputs={inputs} outputs={outputs} capturePorts={data.capturePorts}
    playbackPorts={data.playbackPorts} change={change} patchToolbar={patchToolbar} />;
}
