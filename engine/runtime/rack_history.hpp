#pragma once

#include "../routing/effect_rack.hpp"
#include "../vst3/protocol/block_protocol.hpp"
#include <algorithm>

namespace klangkern {

// Each stored source is timestamped by its graph latency. At a junction, read
// older blocks of the faster sources so every input has the same timestamp.
class RackHistory {
public:
    static constexpr unsigned depth = effect_rack::count * vst3::latency_blocks + 1;
    using Block = std::array<float, vst3::maximum_frames>;
    using Delays = std::array<unsigned, effect_rack::last_source>;

    static unsigned input_delay(const Delays& delays, unsigned sources) noexcept {
        unsigned delay = 0;
        for (; sources; sources &= sources - 1)
            delay = std::max(delay, delays[__builtin_ctz(sources)]);
        return delay;
    }

    void invalidate(unsigned source) noexcept { valid[source - 1] = 0; }
    void begin(unsigned frames) noexcept {
        current = (current + 1) % depth;
        if (frames != previous_frames) {
            valid.fill(0);
            previous_frames = frames;
        }
    }
    Block& write(unsigned source) noexcept {
        auto& count = valid[source - 1];
        count = std::min(count + 1, depth);
        return blocks[source - 1][current];
    }
    float read(unsigned source, unsigned age, unsigned frame) const noexcept {
        if (age >= valid[source - 1]) return 0.f;
        return blocks[source - 1][(current + depth - age) % depth][frame];
    }
    float mix(const Delays& delays, unsigned sources, unsigned delay, unsigned frame) const noexcept {
        float sample = 0.f;
        for (; sources; sources &= sources - 1) {
            const unsigned index = __builtin_ctz(sources);
            sample += read(index + 1, delay - delays[index], frame);
        }
        return std::isfinite(sample) ? sample : 0.f;
    }

private:
    std::array<std::array<Block, depth>, effect_rack::last_source> blocks{};
    std::array<unsigned, effect_rack::last_source> valid{};
    unsigned current{}, previous_frames{};
};
}
