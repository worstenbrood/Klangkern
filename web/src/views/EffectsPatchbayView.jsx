import React from 'react';
import { EffectsPatchbay } from '../components/patchbay/EffectsPatchbay.jsx';

export default function EffectsPatchbayView({ data, inputs, outputs, change, rackBusy, saveRack, stereoMixer, hiddenEffectKinds }) {
  if (!data?.effectRack || !data.effectPlugins) return null;

  return <EffectsPatchbay key={data.deviceProfile} rack={data.effectRack} plugins={data.effectPlugins}
    inputs={inputs} outputs={outputs} change={change} save={saveRack} busy={rackBusy} stereoMixer={stereoMixer}
    hiddenEffectKinds={hiddenEffectKinds} />;
}
