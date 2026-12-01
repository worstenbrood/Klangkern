#pragma once

#include <jack/jack.h>

#include <string>
#include <vector>

namespace hardware_ports {

inline constexpr auto playback_unavailable = "playback_unavailable";
inline constexpr auto port_unavailable = "hardware_port_unavailable";
inline constexpr auto connection_failed = "jack_connection_failed";
inline constexpr auto settings_write_failed = "hardware_settings_write_failed";
inline constexpr auto system_playback_prefix = "system:playback_";

inline std::string playback_name(unsigned channel)
{
    return system_playback_prefix + std::to_string(channel);
}

inline bool is_physical_playback(jack_client_t* client, const std::string& name)
{
    constexpr int required_flags = JackPortIsInput | JackPortIsPhysical;
    const auto* port = jack_port_by_name(client, name.c_str());
    return port && (jack_port_flags(port) & required_flags) == required_flags;
}

inline bool matches(jack_client_t* client, const std::string& name, unsigned direction)
{
    const auto* port = jack_port_by_name(client, name.c_str());
    const auto flags = direction | JackPortIsPhysical;
    return port && (jack_port_flags(port) & flags) == flags
        && std::string(jack_port_type(port)) == JACK_DEFAULT_AUDIO_TYPE;
}

inline bool has_channel(jack_client_t* client, unsigned direction, unsigned id)
{
    const auto** ports = jack_get_ports(client, nullptr, JACK_DEFAULT_AUDIO_TYPE, direction | JackPortIsPhysical);
    unsigned count = 0;
    while (ports && count < id && ports[count])
        ++count;
    jack_free(ports);
    return count == id;
}

inline std::vector<std::string> connections(jack_client_t* client, jack_port_t* mixer_port, unsigned direction)
{
    std::vector<std::string> result;
    const auto** ports = jack_port_get_connections(mixer_port);
    for (std::size_t index = 0; ports && ports[index]; ++index) {
        if (matches(client, ports[index], direction))
            result.emplace_back(ports[index]);
    }
    jack_free(ports);
    return result;
}

// Runs on the control thread. Non-hardware connections are left alone.
inline bool update(jack_client_t* client, jack_port_t* port, unsigned direction,
    const std::string& hardware, bool connect)
{
    const auto* mixer = jack_port_name(port);
    const bool capture = direction == JackPortIsOutput;
    const char* from = capture ? hardware.c_str() : mixer;
    const char* to = capture ? mixer : hardware.c_str();
    const int result = connect ? jack_connect(client, from, to) : jack_disconnect(client, from, to);
    return result == 0 || static_cast<bool>(jack_port_connected_to(port, hardware.c_str())) == connect;
}

inline const char* select(jack_client_t* client, jack_port_t* port, unsigned direction, const std::string& target)
{
    if (!target.empty() && !matches(client, target, direction))
        return port_unavailable;

    const auto previous = connections(client, port, direction);
    std::vector<std::string> removed;
    for (const auto& hardware : previous) {
        if (hardware == target)
            continue;
        if (!update(client, port, direction, hardware, false)) {
            for (const auto& name : removed)
                update(client, port, direction, name, true);
            return connection_failed;
        }
        removed.push_back(hardware);
    }
    if (!target.empty() && !jack_port_connected_to(port, target.c_str())
        && !update(client, port, direction, target, true)) {
        for (const auto& name : removed)
            update(client, port, direction, name, true);
        return connection_failed;
    }
    return nullptr;
}

} // namespace hardware_ports
