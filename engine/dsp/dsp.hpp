#pragma once
#include <cmath>
inline bool channel_is_silent(bool muted, unsigned solo_mask, unsigned channel) noexcept {
    return muted || (solo_mask != 0 && (solo_mask & (1u << channel)) == 0);
}
inline float process_sample(float x, float gain, bool mute) noexcept {
    if (mute) return 0.f;
    const float sample = x * gain;
    return std::isfinite(sample) ? sample : 0.f;
}
