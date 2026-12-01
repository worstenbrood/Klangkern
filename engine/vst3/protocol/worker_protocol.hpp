#pragma once

#include "vst3_worker.pb.h"
#include "../../ipc/protobuf_frame.hpp"
#include <arpa/inet.h>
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
    const auto network_size = htonl(static_cast<std::uint32_t>(size));
    std::cout.write(reinterpret_cast<const char*>(&network_size), sizeof(network_size));
    if (!reply.SerializeToOstream(&std::cout) || !std::cout.flush())
        throw std::runtime_error("Could not write VST3 worker reply");
}
}
