#pragma once

#include <atomic>
#include <functional>
#include "control.pb.h"

using ControlCommand = std::function<klangkern::control::Reply(const klangkern::control::Request&)>;

// Serves blocking IPC on the control thread, outside JACK callbacks.
int run_control_socket(const char* path, const std::atomic<bool>& running,
    const ControlCommand& handle_command, const std::function<void()>& maintain);
