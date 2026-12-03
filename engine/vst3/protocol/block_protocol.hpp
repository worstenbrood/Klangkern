#pragma once

#include <array>
#include <cstdint>

namespace vst3 {
constexpr unsigned maximum_parameters = 32;
constexpr unsigned maximum_frames = 2048;
constexpr unsigned latency_blocks = 2;
constexpr std::uint32_t maximum_plugin_latency = 16384;
constexpr unsigned queue_capacity = latency_blocks + 2;
constexpr std::uint32_t ready = 0x4b4b5635;
constexpr std::uint32_t deferred_ready = 0x4b4b5636;
constexpr std::uint32_t ready_with_latency = 0x4b4b5637;
constexpr std::uint32_t activate_worker = 0;
constexpr std::uint32_t deactivate_worker = UINT32_MAX;
constexpr std::uint32_t pending_block = 0;
constexpr std::uint32_t processed_block = 1;
constexpr std::uint32_t failed_block = 2;
constexpr std::uint32_t processed_block_with_latency = 3;

struct Request {
    std::uint32_t frames;
    std::array<float, maximum_parameters> parameters;
};
static_assert(sizeof(Request) == sizeof(std::uint32_t) + maximum_parameters * sizeof(float));
}
