#pragma once

#include <csignal>
#include <functional>
#include <string>

using ControlCommand = std::function<std::string(const std::string&)>;

// Serves blocking IPC on the control thread, outside JACK callbacks.
int run_control_socket(const char* path, const volatile std::sig_atomic_t& running,
    const ControlCommand& handle_command);
