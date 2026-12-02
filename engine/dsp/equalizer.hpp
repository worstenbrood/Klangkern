#pragma once

#include <array>
#include <cmath>

class ThreeBandEqualizer {
public:
    enum Band { low_band, mid_band, high_band, band_count };
    using Gains = std::array<float, band_count>;

    void configure(float sample_rate) noexcept
    {
        low_alpha_ = coefficient(low_split_hz, sample_rate);
        high_alpha_ = coefficient(high_split_hz, sample_rate);
    }

    void begin_block(const Gains& targets, unsigned frames, bool new_source) noexcept
    {
        if (new_source)
            low_ = high_lowpass_ = 0.f;
        targets_ = targets;
        const Gains unity{1.f, 1.f, 1.f};
        flat_ = gains_ == unity && targets_ == unity;
        for (unsigned band = 0; band < band_count; ++band)
            steps_[band] = frames ? (targets_[band] - gains_[band]) / frames : 0.f;
    }

    float process(float sample) noexcept
    {
        if (!std::isfinite(sample))
            sample = 0.f;

        low_ += low_alpha_ * (sample - low_);
        high_lowpass_ += high_alpha_ * (sample - high_lowpass_);
        if (flat_) return sample;
        for (unsigned band = 0; band < band_count; ++band)
            gains_[band] += steps_[band];

        // The three bands sum to the original sample at unity.
        const float output = sample
            + (gains_[low_band] - 1.f) * low_
            + (gains_[mid_band] - 1.f) * (high_lowpass_ - low_)
            + (gains_[high_band] - 1.f) * (sample - high_lowpass_);
        return std::isfinite(output) ? output : 0.f;
    }

    void end_block() noexcept
    {
        gains_ = targets_;
        if (!std::isfinite(low_) || std::fabs(low_) < silence_floor)
            low_ = 0.f;
        if (!std::isfinite(high_lowpass_) || std::fabs(high_lowpass_) < silence_floor)
            high_lowpass_ = 0.f;
    }

private:
    static constexpr float low_split_hz = 250.f;
    static constexpr float high_split_hz = 2500.f;
    static constexpr float two_pi = 6.28318530718f;
    static constexpr float silence_floor = 1e-20f;

    static float coefficient(float frequency, float sample_rate) noexcept
    {
        return -std::expm1(-two_pi * frequency / sample_rate);
    }

    Gains gains_{1.f, 1.f, 1.f};
    Gains targets_{gains_};
    Gains steps_{};
    float low_alpha_{};
    float high_alpha_{};
    float low_{};
    float high_lowpass_{};
    bool flat_{};
};
