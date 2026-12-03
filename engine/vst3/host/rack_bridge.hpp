#pragma once

#include "../protocol/block_protocol.hpp"

#include <array>
#include <atomic>
#include <chrono>
#include <thread>

namespace vst3 {
struct AudioBlock {
    Request request{};
    unsigned sequence{};
    unsigned latency{};
    std::array<float, maximum_frames> samples{};
    std::array<float, maximum_frames> right_samples{};
};

// Each queue has one realtime side and one transport side. Neither copies blocks.
class BlockQueue {
public:
    AudioBlock* writable() noexcept
    {
        const unsigned head = write_index.load(std::memory_order_relaxed);
        return head - read_index.load(std::memory_order_acquire) < slots.size() ? &slots[head % slots.size()] : nullptr;
    }

    void publish() noexcept
    {
        write_index.store(write_index.load(std::memory_order_relaxed) + 1, std::memory_order_release);
    }

    const AudioBlock* readable() const noexcept
    {
        const unsigned tail = read_index.load(std::memory_order_relaxed);
        return tail != write_index.load(std::memory_order_acquire) ? &slots[tail % slots.size()] : nullptr;
    }

    void release() noexcept
    {
        read_index.store(read_index.load(std::memory_order_relaxed) + 1, std::memory_order_release);
    }

private:
    static_assert((queue_capacity & (queue_capacity - 1)) == 0);
    std::array<AudioBlock, queue_capacity> slots{};
    alignas(64) std::atomic<unsigned> write_index{};
    alignas(64) std::atomic<unsigned> read_index{};
};

class RackBridge {
public:
    RackBridge(int to_worker, int from_worker);
    ~RackBridge();
    bool available() const noexcept { return online.load(std::memory_order_acquire); }
    bool processing_failed() const noexcept { return failed.load(std::memory_order_relaxed); }
    unsigned plugin_latency() const noexcept { return latency.load(std::memory_order_relaxed); }
    void set_active(bool active) noexcept { active_route.store(active, std::memory_order_relaxed); }
    void set_assigned(bool value) noexcept { assigned.store(value, std::memory_order_relaxed); }
    BlockQueue requests, responses;

private:
    bool transfer(int fd, void* data, std::size_t length, bool sending,
        std::chrono::steady_clock::time_point deadline);
    void run();

    const int to_worker, from_worker;
    std::atomic<bool> running{true}, online{false}, active_route{false}, assigned{false}, failed{false};
    std::atomic<unsigned> latency{};
    std::thread transport;
};
}
