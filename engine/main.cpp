#include "dsp.hpp"
#include "equalizer.hpp"
#include "hardware_ports.hpp"

#include <jack/jack.h>
#include <poll.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <unistd.h>

#include <array>
#include <atomic>
#include <csignal>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <sstream>
#include <string>

namespace {

constexpr unsigned channel_count = 8;
constexpr int first_channel = 1;
constexpr int disconnected_source = 0;
constexpr float minimum_gain = 0.f;
constexpr float maximum_gain = 2.f;
constexpr float minimum_volume = 0.f;
constexpr float maximum_volume = 1.f;
constexpr float unity_gain = 1.f;
constexpr float unity_volume = 1.f;
constexpr float minimum_eq_db = -12.f;
constexpr float maximum_eq_db = 12.f;
constexpr float amplitude_db_scale = 20.f;
constexpr std::array<const char*, ThreeBandEqualizer::band_count> eq_bands{"low", "mid", "high"};
constexpr auto jack_client_name = "klangkern";
constexpr auto physical_output_setting = "/.klangkern/connect-physical-outputs";
constexpr std::size_t command_limit = 1024;
constexpr int control_backlog = 8;
constexpr int control_poll_interval_ms = 200;
constexpr timeval control_peer_timeout{1, 0};
constexpr mode_t control_socket_umask = S_IRWXG | S_IRWXO;

static_assert(std::atomic<float>::is_always_lock_free);
static_assert(std::atomic<unsigned>::is_always_lock_free);

std::array<jack_port_t*, channel_count> inputs{}, outputs{};
std::array<std::atomic<float>, channel_count> gains{}, volumes{}, input_peaks{}, output_peaks{};
std::array<std::atomic<unsigned>, channel_count> sources{};
std::array<std::array<std::atomic<float>, ThreeBandEqualizer::band_count>, channel_count> eq_gains{};
std::array<ThreeBandEqualizer::Gains, channel_count> eq_decibels{}; // Control thread only.
std::array<std::atomic<bool>, channel_count> mutes{};
std::array<std::atomic<unsigned>, channel_count> mute_generations{}, settled_mute_generations{};
std::atomic<unsigned> solo_mask{0};
std::atomic<unsigned> xruns{0};

// Only the audio callback uses these values to carry the ramp between blocks.
std::array<float, channel_count> levels{};
std::array<unsigned, channel_count> previous_sources{};
std::array<ThreeBandEqualizer, channel_count> equalizers{};

volatile std::sig_atomic_t running = 1;

void stop(int)
{
    running = 0;
}

void shutdown(void*)
{
    running = 0;
}

int xrun(void*)
{
    ++xruns;
    return 0;
}

// JACK owns the buffers. The callback never allocates, performs IPC, or waits.
int process(jack_nframes_t frame_count, void*)
{
    const unsigned solo = solo_mask.load(std::memory_order_relaxed);
    std::array<const float*, channel_count> input_buffers{};
    std::array<float, channel_count> input_gains{};

    for (unsigned channel = 0; channel < channel_count; ++channel) {
        const auto* input = static_cast<const float*>(jack_port_get_buffer(inputs[channel], frame_count));
        input_buffers[channel] = input;
        const float gain = gains[channel].load(std::memory_order_relaxed);
        input_gains[channel] = gain;
        float peak = 0.f;

        for (jack_nframes_t frame = 0; frame < frame_count; ++frame) {
            const float sample = process_sample(input[frame], gain, false);
            peak = std::fmax(peak, std::fabs(sample));
        }

        input_peaks[channel].store(peak, std::memory_order_relaxed);
    }

    for (unsigned channel = 0; channel < channel_count; ++channel) {
        auto* output = static_cast<float*>(jack_port_get_buffer(outputs[channel], frame_count));
        const unsigned source = sources[channel].load(std::memory_order_relaxed);
        const auto* input = source != disconnected_source ? input_buffers[source - first_channel] : nullptr;
        const unsigned mute_generation = mute_generations[channel].load(std::memory_order_acquire);
        const bool muted = mutes[channel].load(std::memory_order_relaxed);
        const bool silent = !input || channel_is_silent(muted, solo, channel);
        const float target = silent ? 0.f
            : input_gains[source - first_channel] * volumes[channel].load(std::memory_order_relaxed);

        // A newly patched source must start its ramp at zero.
        const bool source_changed = source != previous_sources[channel];
        float level = source_changed ? 0.f : levels[channel];
        const float step = frame_count ? (target - level) / frame_count : 0.f;
        float peak = 0.f;
        auto& equalizer = equalizers[channel];
        ThreeBandEqualizer::Gains band_gains{};
        for (unsigned band = 0; band < eq_bands.size(); ++band)
            band_gains[band] = eq_gains[channel][band].load(std::memory_order_relaxed);
        equalizer.begin_block(band_gains, frame_count, source_changed);

        for (jack_nframes_t frame = 0; frame < frame_count; ++frame) {
            level += step;
            output[frame] = input ? process_sample(equalizer.process(input[frame]), level, false) : 0.f;
            peak = std::fmax(peak, std::fabs(output[frame]));
        }

        equalizer.end_block();
        levels[channel] = target;
        previous_sources[channel] = source;
        output_peaks[channel].store(peak, std::memory_order_relaxed);
        // A hardware connection must wait until the mute ramp has completed.
        if (muted)
            settled_mute_generations[channel].store(mute_generation, std::memory_order_release);
    }

    return 0;
}

std::string playback_port_name(unsigned channel)
{
    return "system:playback_" + std::to_string(channel + first_channel);
}

bool is_physical_playback(jack_client_t* client, const std::string& name)
{
    constexpr int required_flags = JackPortIsInput | JackPortIsPhysical;
    const auto* port = jack_port_by_name(client, name.c_str());
    return port && (jack_port_flags(port) & required_flags) == required_flags;
}

const char* set_physical_playback(jack_client_t* client, unsigned channel, bool connect)
{
    const auto playback = playback_port_name(channel);
    if (!is_physical_playback(client, playback))
        return "playback_unavailable";

    if (static_cast<bool>(jack_port_connected_to(outputs[channel], playback.c_str())) == connect)
        return nullptr;

    const auto* output_name = jack_port_name(outputs[channel]);
    const int result = connect ? jack_connect(client, output_name, playback.c_str())
        : jack_disconnect(client, output_name, playback.c_str());
    if (result != 0 && static_cast<bool>(jack_port_connected_to(outputs[channel], playback.c_str())) != connect)
        return "jack_connection_failed";

    return nullptr;
}

void connect_configured_outputs(jack_client_t* client)
{
    const char* home = std::getenv("HOME");
    if (!home || !*home)
        return;

    const auto setting = std::string(home) + physical_output_setting;
    if (access(setting.c_str(), F_OK) != 0)
        return;

    // Startup settings are still muted and IPC controls are not yet available.
    for (unsigned channel = 0; channel < channel_count; ++channel) {
        if (const auto* reason = set_physical_playback(client, channel, true))
            std::fprintf(stderr, "Could not connect output %u: %s\n", channel + first_channel, reason);
    }
}

std::string status_json(jack_client_t* client)
{
    std::ostringstream json;
    json << "{\"sampleRate\":" << jack_get_sample_rate(client)
         << ",\"bufferSize\":" << jack_get_buffer_size(client)
         << ",\"xruns\":" << xruns.load()
         << ",\"capturePorts\":";
    hardware_ports::write_available(json, client, JackPortIsOutput);
    json << ",\"playbackPorts\":";
    hardware_ports::write_available(json, client, JackPortIsInput);
    json << ",\"channels\":[";

    const unsigned solo = solo_mask.load(std::memory_order_relaxed);
    for (unsigned channel = 0; channel < channel_count; ++channel) {
        if (channel != 0)
            json << ',';

        json << "{\"id\":" << channel + first_channel
             << ",\"gain\":" << gains[channel].load()
             << ",\"volume\":" << volumes[channel].load()
             << ",\"mute\":" << (mutes[channel].load() ? "true" : "false")
             << ",\"solo\":" << ((solo & (1u << channel)) ? "true" : "false")
             << ",\"source\":" << sources[channel].load()
             << ",\"inputPeak\":" << input_peaks[channel].load()
             << ",\"peak\":" << output_peaks[channel].load();
        for (unsigned band = 0; band < eq_bands.size(); ++band)
            json << ",\"" << eq_bands[band] << "\":" << eq_decibels[channel][band];
        const auto playback = playback_port_name(channel);
        json << ",\"physicalConnected\":"
             << (!is_physical_playback(client, playback) ? "null"
                 : jack_port_connected_to(outputs[channel], playback.c_str()) ? "true" : "false");
        json << ",\"capturePort\":";
        hardware_ports::write_connection(json, client, inputs[channel], JackPortIsOutput);
        json << ",\"playbackPort\":";
        hardware_ports::write_connection(json, client, outputs[channel], JackPortIsInput);
        json << '}';
    }

    json << "]}";
    return json.str();
}

bool output_is_settled_muted(unsigned channel)
{
    return mutes[channel].load()
        && settled_mute_generations[channel].load(std::memory_order_acquire) == mute_generations[channel].load();
}

std::string handle_command(const std::string& line, jack_client_t* client)
{
    constexpr auto success = "{\"ok\":true}";
    constexpr auto invalid = "{\"ok\":false}";

    std::istringstream command(line);
    std::string operation, extra;
    command >> operation;

    if (operation == "status")
        return (command >> extra) ? invalid : status_json(client);

    int id;
    if (!(command >> id) || id < first_channel || id > static_cast<int>(channel_count))
        return invalid;

    const auto channel = static_cast<unsigned>(id - first_channel);
    if (operation == "capturePort" || operation == "playbackPort") {
        const bool capture = operation == "capturePort";
        if (capture) {
            for (unsigned output = 0; output < channel_count; ++output) {
                if (sources[output].load() == channel + first_channel && !output_is_settled_muted(output))
                    return "{\"ok\":false,\"reason\":\"capture_in_use\"}";
            }
        } else if (!output_is_settled_muted(channel)) {
            return "{\"ok\":false,\"reason\":\"output_active\"}";
        }

        std::string target;
        if (command.get() == ' ')
            std::getline(command, target);
        else if (!command.eof())
            return invalid;
        auto* port = capture ? inputs[channel] : outputs[channel];
        if (const auto* reason = hardware_ports::select(client, port,
                capture ? JackPortIsOutput : JackPortIsInput, target))
            return std::string("{\"ok\":false,\"reason\":\"") + reason + "\"}";
        return success;
    }
    if (operation == "source") {
        int source;
        if (!(command >> source) || (command >> extra) || source < disconnected_source
            || source > static_cast<int>(channel_count))
            return invalid;
        if (!mutes[channel].load())
            return "{\"ok\":false,\"reason\":\"output_active\"}";

        sources[channel].store(static_cast<unsigned>(source));
        return success;
    }

    float value;
    if (!(command >> value) || (command >> extra) || !std::isfinite(value))
        return invalid;

    if (operation == "physical" && (value == 0 || value == 1)) {
        if (!mutes[channel].load())
            return "{\"ok\":false,\"reason\":\"output_active\"}";
        if (settled_mute_generations[channel].load(std::memory_order_acquire) != mute_generations[channel].load())
            return "{\"ok\":false,\"reason\":\"mute_pending\"}";

        if (const auto* reason = set_physical_playback(client, channel, value == 1))
            return std::string("{\"ok\":false,\"reason\":\"") + reason + "\"}";
        return success;
    }

    for (unsigned band = 0; band < eq_bands.size(); ++band) {
        if (operation != eq_bands[band])
            continue;
        if (value < minimum_eq_db || value > maximum_eq_db)
            return invalid;

        eq_decibels[channel][band] = value;
        eq_gains[channel][band].store(std::pow(10.f, value / amplitude_db_scale), std::memory_order_relaxed);
        return success;
    }

    if (operation == "gain" && value >= minimum_gain && value <= maximum_gain) {
        gains[channel] = value;
    } else if (operation == "volume" && value >= minimum_volume && value <= maximum_volume) {
        volumes[channel] = value;
    } else if (operation == "mute" && (value == 0 || value == 1)) {
        const bool muted = value == 1;
        if (mutes[channel].load() != muted) {
            mutes[channel].store(muted, std::memory_order_relaxed);
            mute_generations[channel].fetch_add(1, std::memory_order_release);
        }
    } else if (operation == "solo" && (value == 0 || value == 1)) {
        const unsigned bit = 1u << channel;
        const unsigned solo = solo_mask.load(std::memory_order_relaxed);
        solo_mask.store(value == 1 ? solo | bit : solo & ~bit, std::memory_order_relaxed);
    } else {
        return invalid;
    }

    return success;
}

bool register_ports(jack_client_t* client)
{
    for (unsigned channel = 0; channel < channel_count; ++channel) {
        gains[channel] = unity_gain;
        volumes[channel] = unity_volume;
        mutes[channel] = true;
        sources[channel] = channel + first_channel;
        for (auto& gain : eq_gains[channel])
            gain = unity_gain;
        equalizers[channel].configure(static_cast<float>(jack_get_sample_rate(client)));

        const auto suffix = std::to_string(channel + first_channel);
        inputs[channel] = jack_port_register(client, ("in_" + suffix).c_str(), JACK_DEFAULT_AUDIO_TYPE, JackPortIsInput, 0);
        outputs[channel] = jack_port_register(client, ("out_" + suffix).c_str(), JACK_DEFAULT_AUDIO_TYPE, JackPortIsOutput, 0);
        if (!inputs[channel] || !outputs[channel])
            return false;
    }

    return true;
}

// The control loop handles one request at a time outside the audio callback.
int run_control_socket(const char* path, jack_client_t* client)
{
    const int listener = socket(AF_UNIX, SOCK_STREAM, 0);
    sockaddr_un address{};
    address.sun_family = AF_UNIX;
    std::strcpy(address.sun_path, path);
    umask(control_socket_umask);
    unlink(path);

    if (listener < 0 || bind(listener, reinterpret_cast<sockaddr*>(&address), sizeof(address))
        || listen(listener, control_backlog)) {
        std::perror("socket");
        if (listener >= 0)
            close(listener);
        return 1;
    }

    while (running) {
        pollfd poll_listener{listener, POLLIN, 0};
        if (poll(&poll_listener, 1, control_poll_interval_ms) <= 0)
            continue;

        const int peer = accept(listener, nullptr, nullptr);
        if (peer < 0)
            continue;

        setsockopt(peer, SOL_SOCKET, SO_RCVTIMEO, &control_peer_timeout, sizeof(control_peer_timeout));
        setsockopt(peer, SOL_SOCKET, SO_SNDTIMEO, &control_peer_timeout, sizeof(control_peer_timeout));

        std::string line;
        char character;
        while (line.size() < command_limit && read(peer, &character, 1) == 1 && character != '\n')
            line += character;

        const auto response = handle_command(line, client) + "\n";
        std::size_t sent = 0;
        while (sent < response.size()) {
            const auto written = send(peer, response.data() + sent, response.size() - sent, MSG_NOSIGNAL);
            if (written <= 0)
                break;
            sent += static_cast<std::size_t>(written);
        }
        close(peer);
    }

    close(listener);
    unlink(path);
    return 0;
}

} // namespace

int main(int argc, char** argv)
{
    if (argc != 2 || std::strlen(argv[1]) >= sizeof(sockaddr_un::sun_path))
        return 2;

    std::signal(SIGINT, stop);
    std::signal(SIGTERM, stop);
    std::signal(SIGPIPE, SIG_IGN);

    auto* client = jack_client_open(jack_client_name, JackNoStartServer, nullptr);
    if (!client) {
        std::fprintf(stderr, "JACK unavailable\n");
        return 1;
    }

    if (!register_ports(client)) {
        jack_client_close(client);
        return 1;
    }

    jack_set_process_callback(client, process, nullptr);
    jack_set_xrun_callback(client, xrun, nullptr);
    jack_on_shutdown(client, shutdown, nullptr);
    if (jack_activate(client) != 0) {
        jack_client_close(client);
        return 1;
    }

    connect_configured_outputs(client);
    const int result = run_control_socket(argv[1], client);
    jack_client_close(client);
    return result;
}
