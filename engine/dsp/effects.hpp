#pragma once

#include <cmath>

constexpr float default_saturation_drive = 3.f;
constexpr float max_saturation_drive = 10.f;

// Drive and blend are ramped by the caller.
inline float apply_saturation(float sample, float input_gain, float blend,
    float drive = default_saturation_drive) noexcept
{
    if (blend == 0.f || drive == 0.f)
        return sample;

    // The channel ramp applies input gain and output volume after this calculation.
    // Including input gain in the denominator drives the effect before the fader.
    const float shaped = sample / (1.f + drive * std::fabs(sample * input_gain)) * (1.f + drive);
    return sample + blend * (shaped - sample);
}
