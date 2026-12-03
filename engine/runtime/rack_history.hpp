#pragma once

#include "../dsp/dsp.hpp"
#include "../routing/effect_rack.hpp"
#include "../vst3/protocol/block_protocol.hpp"
#include <algorithm>

namespace klangkern {

// Each stored source is timestamped by its graph latency. At a junction, read
// older samples of the faster sources so every input has the same timestamp.
class RackHistory {
public:
    static constexpr unsigned depth = effect_rack::count * vst3::latency_blocks + 1;
    static constexpr unsigned history_samples = depth * vst3::maximum_frames
        + effect_rack::count * vst3::maximum_plugin_latency;
    using Block = std::array<float, vst3::maximum_frames>;
    using Delays = std::array<unsigned, effect_rack::last_source>;
    using Inputs = std::array<const float*, effect_rack::count>;
    using Gains = std::array<float, effect_rack::count>;

    struct Tap {
        const float* samples{};
        float gain{1.f};
        bool apply_gain{};
        const float* older_samples{};
        unsigned split{};

        static Tap stored(const float* samples) noexcept {
            return {samples};
        }
        static Tap live(const float* samples, float gain) noexcept {
            return {samples, gain, true};
        }
        float sample(unsigned frame) const noexcept {
            if (frame < split) return older_samples ? older_samples[frame] : 0.f;
            frame -= split;
            if (!samples) return 0.f;
            return apply_gain ? process_sample(samples[frame], gain, false) : samples[frame];
        }
    };

    struct Mix {
        std::array<Tap, effect_rack::last_source> taps;
        unsigned count{};

        float sample(unsigned frame) const noexcept {
            if (count < 2) return count ? taps[0].sample(frame) : 0.f;
            float sum = 0.f;
            for (unsigned i = 0; i < count; ++i) sum += taps[i].sample(frame);
            return std::isfinite(sum) ? sum : 0.f;
        }
    };

    static unsigned input_delay(const Delays& delays, unsigned sources) noexcept {
        unsigned delay = 0;
        for (; sources; sources &= sources - 1)
            delay = std::max(delay, delays[__builtin_ctz(sources)]);
        return delay;
    }

    void invalidate(unsigned source) noexcept { valid[source - 1] = 0; }
    void begin(unsigned frames) noexcept {
        if (frames != previous_frames) {
            valid.fill(0);
            previous_frames = frames;
            block_count = frames ? history_samples / frames : 0;
            current = 0;
        } else if (block_count && ++current == block_count) {
            current = 0;
        }
    }
    float* write(unsigned source) noexcept {
        auto& count = valid[source - 1];
        count = std::min(count + 1, block_count);
        return samples[source - 1].data() + current * previous_frames;
    }
    const float* read(unsigned source, unsigned age) const noexcept {
        if (age >= valid[source - 1]) return nullptr;
        const auto block = age <= current ? current - age : current + block_count - age;
        return samples[source - 1].data() + block * previous_frames;
    }
    Tap tap(unsigned source, unsigned age, const Inputs& inputs, const Gains& gains) const noexcept {
        if (age && previous_frames) {
            const auto age_in_blocks = age / previous_frames;
            const auto split = age % previous_frames;
            Tap result = Tap::stored(read(source, age_in_blocks));
            if (split) {
                if (const auto* block = read(source, age_in_blocks + 1))
                    result.older_samples = block + previous_frames - split;
                result.split = split;
            }
            return result;
        }
        if (const auto* block = read(source, age)) return Tap::stored(block);
        if (age == 0 && source <= inputs.size()) return Tap::live(inputs[source - 1], gains[source - 1]);
        return {};
    }
    Mix mix(const Delays& delays, unsigned sources, unsigned delay, const Inputs& inputs, const Gains& gains) const noexcept {
        Mix mix;
        for (; sources; sources &= sources - 1) {
            const unsigned index = __builtin_ctz(sources);
            const auto source = tap(index + 1, delay - delays[index], inputs, gains);
            if (source.samples || source.older_samples) mix.taps[mix.count++] = source;
        }
        return mix;
    }

private:
    std::array<std::array<float, history_samples>, effect_rack::last_source> samples{};
    std::array<unsigned, effect_rack::last_source> valid{};
    unsigned current{}, previous_frames{}, block_count{};
};
}
