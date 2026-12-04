#pragma once

#include "../dsp/dsp.hpp"
#include "../routing/effect_rack.hpp"
#include "../vst3/protocol/block_protocol.hpp"
#include <algorithm>
#include <memory>

namespace klangkern {

// Each stored source is timestamped by its graph latency. At a junction, read
// older samples of the faster sources so every input has the same timestamp.
class RackHistory {
public:
    using Block = std::array<float, vst3::maximum_frames>;
    using Delays = std::array<unsigned, effect_rack::last_source>;
    using Inputs = std::array<const float*, effect_rack::channel_count>;
    using Gains = std::array<float, effect_rack::channel_count>;

    struct Ring {
        explicit Ring(unsigned size) : capacity(size), samples(std::make_unique<float[]>(size)) {}
        const unsigned capacity;
        const std::unique_ptr<float[]> samples;
        unsigned valid{}; // JACK thread only.
    };
    using Storage = std::array<std::shared_ptr<Ring>, effect_rack::last_source>;
    void use(const Storage& storage) noexcept { rings = &storage; }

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

    static unsigned input_delay(const Delays& delays, effect_rack::Sources sources) noexcept {
        unsigned delay = 0;
        while (const auto source = sources.take_first())
            delay = std::max(delay, delays[source - 1]);
        return delay;
    }

    void invalidate(unsigned source) noexcept {
        if (auto* ring = (*rings)[source - 1].get()) ring->valid = 0;
    }
    void begin(unsigned frames) noexcept {
        if (frames != previous_frames) {
            for (const auto& ring : *rings) if (ring) ring->valid = 0;
            previous_frames = frames;
            current = 0;
        } else ++current;
    }
    float* write(unsigned source) noexcept {
        auto* ring = (*rings)[source - 1].get();
        if (!ring || !previous_frames) return nullptr;
        const auto blocks = ring->capacity / previous_frames;
        if (!blocks) return nullptr;
        ring->valid = std::min(ring->valid + 1, blocks);
        return ring->samples.get() + current % blocks * previous_frames;
    }
    const float* read(unsigned source, unsigned age) const noexcept {
        const auto* ring = rings ? (*rings)[source - 1].get() : nullptr;
        if (!ring || !previous_frames || age >= ring->valid) return nullptr;
        const auto blocks = ring->capacity / previous_frames;
        if (!blocks) return nullptr;
        const auto block = (current % blocks + blocks - age) % blocks;
        return ring->samples.get() + block * previous_frames;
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
    Mix mix(const Delays& delays, effect_rack::Sources sources, unsigned delay, const Inputs& inputs, const Gains& gains) const noexcept {
        Mix mix;
        while (const auto source = sources.take_first()) {
            const auto input = tap(source, delay - delays[source - 1], inputs, gains);
            if (input.samples || input.older_samples) mix.taps[mix.count++] = input;
        }
        return mix;
    }

private:
    const Storage* rings{};
    std::uint64_t current{};
    unsigned previous_frames{};
};
}
