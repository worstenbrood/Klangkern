#pragma once

#include <csignal>
#include <functional>
#include "control.pb.h"

using ControlCommand = std::function<klangkern::control::Reply(const klangkern::control::Request&)>;

// Serves blocking IPC on the control thread, outside JACK callbacks.
int run_control_socket(const char* path, const volatile std::sig_atomic_t& running,
    const ControlCommand& handle_command);
