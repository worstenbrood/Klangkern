import React from 'react';
import { EffectRackPanel } from '../components/effects/EffectRackPanel.jsx';

export default function EffectsView({
  data, rackBusy, saveRack, effectType, setEffectType, hiddenEffectKinds, effectToolbar, effectRackLimit,
}) {
  if (!data?.effectRack || !data.effectPlugins) return null;
  return (
    <EffectRackPanel key={data.deviceProfile} deviceProfile={data.deviceProfile}
      rack={data.effectRack} plugins={data.effectPlugins}
      hiddenEffectKinds={hiddenEffectKinds} limit={effectRackLimit}
      vst3AvailableKinds={data.vst3AvailableKinds ?? []} vst3UnavailableSlots={data.vst3UnavailableSlots ?? []}
      save={saveRack} busy={rackBusy} effectType={effectType} setEffectType={setEffectType} toolbar={effectToolbar} />
  );
}
