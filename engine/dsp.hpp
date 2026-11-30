#pragma once
#include <cmath>
inline float process_sample(float x, float gain, bool mute) noexcept {
    if (mute) return 0.f;
    const float sample = x * gain;
    return std::isfinite(sample) ? sample : 0.f;
}
