import React, { lazy } from 'react';
import { EffectsPatchbay } from '../components/EffectsPatchbay.jsx';

const LegacyPatchbay = lazy(() => import('../components/Patchbay.jsx').then(module => ({ default: module.Patchbay })));

export default function EffectsPatchbayView({ data, inputs, outputs, change, rackBusy, saveRack }) {
  if (!data) return null;
  if (!data.effectRack || !data.effectPlugins)
    return <LegacyPatchbay effects inputs={inputs} outputs={outputs} change={change} />;

  return <EffectsPatchbay key={data.deviceProfile} rack={data.effectRack} plugins={data.effectPlugins}
    inputs={inputs} outputs={outputs} change={change} save={saveRack} busy={rackBusy} />;
}
