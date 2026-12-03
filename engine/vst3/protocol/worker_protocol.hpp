#pragma once

#include "vst3_worker.pb.h"
#include "../../ipc/protobuf_frame.hpp"
#include <array>
#include <cstdint>
#include <iostream>
#include <stdexcept>
#include <string>

namespace vst3_wire {
using klangkern::ipc::protobuf_frame_limit;

inline void write(const klangkern::vst3worker::Reply& reply)
{
    const auto size = reply.ByteSizeLong();
    if (size == 0 || size > protobuf_frame_limit)
        throw std::runtime_error("Invalid VST3 worker reply size");
    const std::array<unsigned char, 4> network_size{
        static_cast<unsigned char>(size >> 24), static_cast<unsigned char>(size >> 16),
        static_cast<unsigned char>(size >> 8), static_cast<unsigned char>(size)};
    std::cout.write(reinterpret_cast<const char*>(network_size.data()), network_size.size());
    if (!reply.SerializeToOstream(&std::cout) || !std::cout.flush())
        throw std::runtime_error("Could not write VST3 worker reply");
}
}
