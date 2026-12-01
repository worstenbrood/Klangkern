const amplitudeDecibelFactor = 20;

export const amplitudeToDecibels = amplitude =>
  amplitude > 0 ? amplitudeDecibelFactor * Math.log10(amplitude) : -Infinity;

export const decibelsToAmplitude = decibels => 10 ** (decibels / amplitudeDecibelFactor);
