#pragma once

#include <array>
#include <cstdint>

namespace vst3 {
constexpr unsigned maximum_parameters = 32;
constexpr unsigned maximum_frames = 2048;
constexpr unsigned latency_blocks = 2;
constexpr unsigned queue_capacity = latency_blocks + 2;
constexpr std::uint32_t ready = 0x4b4b5635;

struct Request {
    std::uint32_t frames;
    std::array<float, maximum_parameters> parameters;
};
}
