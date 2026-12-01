#include "../runtime/engine.hpp"
#include "hardware_ports.hpp"
#include <cstdio>
#include <cstdlib>
#include <unistd.h>

namespace klangkern {
using namespace engine_config;

const char* Engine::set_physical_playback(jack_client_t* client, unsigned channel, bool connect)
{
    const auto playback = hardware_ports::playback_name(channel + first_channel);
    if (!hardware_ports::is_physical_playback(client, playback))
        return hardware_ports::playback_unavailable;

    if (static_cast<bool>(jack_port_connected_to(outputs[channel], playback.c_str())) == connect)
        return nullptr;

    const auto* output_name = jack_port_name(outputs[channel]);
    const int result = connect ? jack_connect(client, output_name, playback.c_str())
        : jack_disconnect(client, output_name, playback.c_str());
    if (result != 0 && static_cast<bool>(jack_port_connected_to(outputs[channel], playback.c_str())) != connect)
        return hardware_ports::connection_failed;

    return nullptr;
}

void Engine::restore_hardware_ports(jack_client_t* client)
{
    const char* home = std::getenv(home_env);
    const char* profile = std::getenv(device_profile_env);
    if (!hardware_settings.load(home, profile, std::getenv(port_profile_env))) {
        std::fprintf(stderr, "Could not read hardware port settings\n");
        return;
    }

    const bool connect_default_outputs = (!profile || !*profile) && home && *home
        && access((std::string(home) + physical_output_setting).c_str(), F_OK) == 0;

    // Startup settings are still muted and IPC controls are not yet available.
    for (unsigned channel = 0; channel < channel_count; ++channel) {
        if (const auto& capture = hardware_settings.capture[channel]) {
            if (const auto* reason = hardware_ports::select(client, inputs[channel], JackPortIsOutput, *capture))
                std::fprintf(stderr, "Could not restore input %u: %s\n", channel + first_channel, reason);
        }

        const auto& playback = hardware_settings.playback[channel];
        const auto* reason = playback
            ? hardware_ports::select(client, outputs[channel], JackPortIsInput, *playback)
            : connect_default_outputs ? set_physical_playback(client, channel, true) : nullptr;
        if (reason)
            std::fprintf(stderr, "Could not connect output %u: %s\n", channel + first_channel, reason);
    }
}

const char* Engine::save_hardware_port(jack_client_t* client, bool capture, unsigned channel, const std::string& target)
{
    auto* port = capture ? inputs[channel] : outputs[channel];
    const unsigned direction = capture ? JackPortIsOutput : JackPortIsInput;
    const auto previous_connections = hardware_ports::connections(client, port, direction);
    if (const auto* reason = hardware_ports::select(client, port, direction, target))
        return reason;

    // The API owns the unified configuration in launcher-managed sessions.
    if (std::getenv(port_profile_env))
        return nullptr;

    auto& selection = (capture ? hardware_settings.capture : hardware_settings.playback)[channel];
    if (selection && *selection == target)
        return nullptr;

    const auto previous_selection = selection;
    selection = target;
    if (hardware_settings.save())
        return nullptr;

    selection = previous_selection;
    hardware_ports::select(client, port, direction, {});
    for (const auto& name : previous_connections)
        hardware_ports::update(client, port, direction, name, true);
    return hardware_ports::settings_write_failed;
}
}
