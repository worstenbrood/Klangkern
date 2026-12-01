import React from 'react';
import { EffectRackPanel } from '../components/EffectRackPanel.jsx';
import { EffectsRack, LegacyOutputEffects } from '../components/EffectsRack.jsx';

export default function EffectsView({ data, outputs, change, rackBusy, saveRack, effectType, setEffectType }) {
  if (!data) return null;
  if (!data.effectRack || !data.effectPlugins) return <EffectsRack outputs={outputs} change={change} />;

  return (
    <>
      <EffectRackPanel key={data.deviceProfile} rack={data.effectRack} plugins={data.effectPlugins}
        vst3AvailableKinds={data.vst3AvailableKinds ?? []} vst3UnavailableSlots={data.vst3UnavailableSlots ?? []}
        save={saveRack} busy={rackBusy} effectType={effectType} setEffectType={setEffectType} />
      <LegacyOutputEffects outputs={outputs} change={change} />
    </>
  );
}
