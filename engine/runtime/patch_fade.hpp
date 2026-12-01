#pragma once

#include <atomic>
#include <limits>

namespace klangkern {

// One serial control-thread writer, one audio-thread reader. The generation
// prevents a repeated edit of the same outputs from reusing an old acknowledgement.
template<unsigned Channels>
class PatchFade {
    static_assert(Channels < std::numeric_limits<unsigned>::digits);
    static constexpr unsigned generation_step = 1u << Channels;
    std::atomic<unsigned> requested{}, settled{};
    unsigned generation{};
public:
    unsigned begin(unsigned outputs) noexcept {
        generation += generation_step;
        const unsigned request = generation | outputs;
        requested.store(request, std::memory_order_release);
        return request;
    }

    bool ready(unsigned request) const noexcept {
        return settled.load(std::memory_order_acquire) == request;
    }

    void end() noexcept { requested.store(0, std::memory_order_release); }

    unsigned snapshot() const noexcept { return requested.load(std::memory_order_acquire); }

    static bool includes(unsigned request, unsigned output) noexcept {
        return request & (1u << output);
    }

    void complete_block(unsigned request) noexcept {
        if (request) settled.store(request, std::memory_order_release);
    }
};

}
