#include "control_socket.hpp"
#include "dsp.hpp"
#include "effects.hpp"
#include "effect_rack.hpp"
#include "equalizer.hpp"
#include "hardware_ports.hpp"
#include "hardware_port_settings.hpp"
#include "vst3/rack_bridge.hpp"

#include <jack/jack.h>
#include <sys/un.h>
#include <unistd.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <csignal>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <limits>
#include <memory>
#include <vector>
#include <sstream>
#include <string>

namespace {

constexpr unsigned channel_count = effect_rack::count;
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

static_assert(std::atomic<float>::is_always_lock_free);
static_assert(std::atomic<unsigned>::is_always_lock_free);

std::array<jack_port_t*, channel_count> inputs{}, outputs{};
std::array<std::atomic<float>, channel_count> gains{}, volumes{}, input_peaks{}, output_peaks{};
std::array<std::atomic<unsigned>, channel_count> sources{};
std::array<std::atomic<bool>, channel_count> saturation{};
std::array<std::atomic<float>, channel_count> saturation_drive{};
std::array<std::array<std::atomic<float>, ThreeBandEqualizer::band_count>, channel_count> eq_gains{};
std::array<ThreeBandEqualizer::Gains, channel_count> eq_decibels{}; // Control thread only.
std::array<std::atomic<bool>, channel_count> mutes{};
std::array<std::atomic<unsigned>, channel_count> mute_generations{}, settled_mute_generations{};
std::atomic<unsigned> solo_mask{0};
std::atomic<unsigned> xruns{0};
HardwarePortSettings<channel_count> hardware_settings; // Control thread only.
effect_rack::Rack rack;
effect_rack::Exchange rack_exchange;
unsigned rack_revision{};
struct VstWorker {
    unsigned kind;
    std::unique_ptr<vst3::RackBridge> bridge;
};
std::vector<VstWorker> vst_workers;

bool assign_workers(effect_rack::Rack& next, const effect_rack::Rack& current, bool require_ready) noexcept
{
    for (unsigned slot = 0; slot < effect_rack::count; ++slot) {
        if (next.slots[slot].kind == current.slots[slot].kind)
            next.slots[slot].worker = current.slots[slot].worker;
    }
    for (unsigned slot = 0; slot < effect_rack::count; ++slot) {
        auto& effect = next.slots[slot];
        if (!internal_plugins::is_external(effect.kind) || effect.worker
            || (require_ready && effect.kind == current.slots[slot].kind))
            continue;
        for (unsigned i = 0; i < vst_workers.size(); ++i) {
            const auto& worker = vst_workers[i];
            if (worker.kind != effect.kind || (require_ready && !worker.bridge->available()))
                continue;
            if (std::none_of(next.slots.begin(), next.slots.end(),
                    [i](const auto& other) { return other.worker == i + 1; })) {
                effect.worker = i + 1;
                break;
            }
        }
        if (require_ready && !effect.worker) return false;
    }
    return true;
}
std::array<std::atomic<unsigned>, channel_count> topology_versions{};

// Only the audio callback uses these values to carry the ramp between blocks.
std::array<float, channel_count> levels{};
std::array<float, channel_count> saturation_mix{};
std::array<float, channel_count> applied_drive{};
std::array<unsigned, channel_count> previous_sources{};
std::array<ThreeBandEqualizer, channel_count> equalizers{};
effect_rack::Rack audio_rack;
std::array<effect_rack::Plan, channel_count> rack_plans{};
struct VstSlot {
    effect_rack::Plan plan;
    vst3::RackBridge* bridge{};
    unsigned first_sequence{};
    const vst3::AudioBlock* wet{};
};
std::array<VstSlot, effect_rack::count> vst_slots{};
unsigned vst_sequence{};
std::array<const internal_plugins::Plugin*, effect_rack::count> audio_plugins{};
unsigned audio_rack_version{};
std::array<float, effect_rack::count> rack_mix{};
std::array<internal_plugins::Values, effect_rack::count> rack_parameters{};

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
    if (rack_exchange.read(audio_rack, audio_rack_version)) {
        for (unsigned output = 0; output < channel_count; ++output) {
            auto& plan = rack_plans[output];
            plan = {};
            const auto route = audio_rack.routes[output];
            if (route && route != effect_rack::disconnected)
                audio_rack.resolve(route, plan);
        }
        for (const auto& slot : vst_slots)
            if (slot.bridge) slot.bridge->set_active(false);
        for (unsigned i = 0; i < effect_rack::count; ++i) {
            const auto& effect = audio_rack.slots[i];
            audio_plugins[i] = internal_plugins::find(effect.kind);
            auto& stage = vst_slots[i];
            auto* next_bridge = effect.worker ? vst_workers[effect.worker - 1].bridge.get() : nullptr;
            if (next_bridge != stage.bridge) stage.first_sequence = vst_sequence;
            stage.bridge = next_bridge;
            stage.plan = {};
            if (stage.bridge) {
                audio_rack.resolve(channel_count + 1 + i, stage.plan);
                stage.bridge->set_active(stage.plan.inputs != 0);
            }
        }
    }
    std::array<float, effect_rack::count> mix_step{}, mix_target{};
    std::array<internal_plugins::Values, effect_rack::count> parameter_step{};
    for (unsigned i = 0; i < effect_rack::count; ++i) {
        const auto& slot = audio_rack.slots[i];
        const auto* plugin = audio_plugins[i];
        bool plugin_bypassed = false;
        if (plugin)
            for (unsigned parameter = 0; parameter < plugin->parameter_count; ++parameter)
                plugin_bypassed |= plugin->parameters[parameter].host_bypass && slot.parameters[parameter] != 0.f;
        mix_target[i] = slot.kind && !slot.bypass && !plugin_bypassed ? 1.f : 0.f;
        if (frame_count) {
            mix_step[i] = (mix_target[i] - rack_mix[i]) / frame_count;
            if (!plugin || !plugin->process) continue;
            for (unsigned parameter = 0; parameter < plugin->parameter_count; ++parameter) {
                if (plugin->parameters[parameter].type == internal_plugins::Type::Float)
                    parameter_step[i][parameter] = (slot.parameters[parameter] - rack_parameters[i][parameter]) / frame_count;
                else
                    rack_parameters[i][parameter] = slot.parameters[parameter];
            }
        }
    }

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

    auto read_input = [&](unsigned index, jack_nframes_t frame) {
        return process_sample(input_buffers[index][frame], input_gains[index], false);
    };
    auto process_effect = [&](unsigned slot, float sum, jack_nframes_t frame, float wet) {
        const auto* plugin = audio_plugins[slot];
        const float mix = rack_mix[slot] + mix_step[slot] * (frame + 1);
        if (!plugin || !plugin->process)
            return sum * (1.f - mix) + wet * mix;
        internal_plugins::Values values{};
        for (unsigned i = 0; i < plugin->parameter_count; ++i)
            values[i] = rack_parameters[slot][i] + parameter_step[slot][i] * (frame + 1);
        return plugin->process(sum, mix, values);
    };

    const auto sequence = vst_sequence++;
    const auto wanted = sequence - vst3::latency_blocks;
    // Transport is owned by a non-realtime thread. The callback only touches bounded queues.
    for (auto& stage : vst_slots) {
        stage.wet = nullptr;
        if (!stage.bridge || !stage.bridge->available()) continue;
        while (const auto* response = stage.bridge->responses.readable()) {
            const auto delta = static_cast<int>(response->sequence - wanted);
            if (delta > 0) break;
            if (delta == 0 && response->request.frames == frame_count
                && static_cast<int>(response->sequence - stage.first_sequence) >= 0) {
                stage.wet = response;
                break;
            }
            stage.bridge->responses.release();
        }
    }
    auto wet_sample = [&](unsigned slot, jack_nframes_t frame) {
        const auto* wet = vst_slots[slot].wet;
        return wet ? process_sample(wet->samples[frame], 1.f, false) : 0.f;
    };
    if (frame_count && frame_count <= vst3::maximum_frames) {
        for (unsigned target = 0; target < effect_rack::count; ++target) {
            auto& stage = vst_slots[target];
            if (!stage.bridge || !stage.bridge->available() || !stage.plan.inputs) continue;
            if (auto* block = stage.bridge->requests.writable()) {
                const auto route = channel_count + 1 + target;
                block->sequence = sequence;
                block->request = {frame_count, audio_rack.slots[target].parameters};
                for (jack_nframes_t frame = 0; frame < frame_count; ++frame) {
                    block->samples[frame] = effect_rack::render(audio_rack, stage.plan, route,
                        [&](unsigned index) { return read_input(index, frame); },
                        [&](unsigned slot, float sum) {
                            return slot == target ? sum : process_effect(slot, sum, frame, wet_sample(slot, frame));
                        });
                }
                stage.bridge->requests.publish();
            }
        }
    }

    for (unsigned channel = 0; channel < channel_count; ++channel) {
        auto* output = static_cast<float*>(jack_port_get_buffer(outputs[channel], frame_count));
        const unsigned route = audio_rack.routes[channel];
        const auto& plan = rack_plans[channel];
        const unsigned source = route ? 0 : sources[channel].load(std::memory_order_relaxed);
        const auto* input = source != disconnected_source ? input_buffers[source - first_channel] : nullptr;
        const unsigned mute_generation = mute_generations[channel].load(std::memory_order_acquire);
        const bool muted = mutes[channel].load(std::memory_order_acquire);
        const bool stale_path = static_cast<int>(audio_rack_version - topology_versions[channel].load()) < 0;
        const bool silent = !(input || plan.inputs) || stale_path || channel_is_silent(muted, solo, channel);
        const float target = silent ? 0.f
            : (route ? 1.f : input_gains[source - first_channel]) * volumes[channel].load(std::memory_order_relaxed);

        // A newly patched source must start its ramp at zero.
        const unsigned path = route ? effect_rack::disconnected + route : source;
        const bool source_changed = path != previous_sources[channel];
        float level = source_changed ? 0.f : levels[channel];
        const float step = frame_count ? (target - level) / frame_count : 0.f;
        float peak = 0.f;
        const float input_gain = input ? input_gains[source - first_channel] : 0.f;
        const float effect_target = saturation[channel].load(std::memory_order_relaxed) ? 1.f : 0.f;
        float effect_mix = saturation_mix[channel];
        const float effect_step = frame_count ? (effect_target - effect_mix) / frame_count : 0.f;
        const float drive_target = saturation_drive[channel].load(std::memory_order_relaxed);
        float drive = applied_drive[channel];
        const float drive_step = frame_count ? (drive_target - drive) / frame_count : 0.f;
        auto& equalizer = equalizers[channel];
        ThreeBandEqualizer::Gains band_gains{};
        for (unsigned band = 0; band < eq_bands.size(); ++band)
            band_gains[band] = eq_gains[channel][band].load(std::memory_order_relaxed);
        equalizer.begin_block(band_gains, frame_count, source_changed);

        for (jack_nframes_t frame = 0; frame < frame_count; ++frame) {
            level += step;
            effect_mix += effect_step;
            drive += drive_step;
            float sample = 0.f;
            if (plan.inputs) {
                sample = effect_rack::render(audio_rack, plan, route,
                    [&](unsigned index) { return read_input(index, frame); },
                    [&](unsigned slot, float sum) {
                        return process_effect(slot, sum, frame, wet_sample(slot, frame));
                    });
                sample = equalizer.process(sample);
            } else if (input) {
                sample = apply_saturation(equalizer.process(process_sample(input[frame], 1.f, false)),
                    input_gain, effect_mix, drive);
            }
            output[frame] = process_sample(sample, level, false);
            peak = std::fmax(peak, std::fabs(output[frame]));
        }

        equalizer.end_block();
        levels[channel] = target;
        saturation_mix[channel] = effect_target;
        applied_drive[channel] = drive_target;
        previous_sources[channel] = path;
        output_peaks[channel].store(peak, std::memory_order_relaxed);
        // A hardware connection must wait until the mute ramp has completed.
        if (muted)
            settled_mute_generations[channel].store(mute_generation, std::memory_order_release);
    }

    for (const auto& stage : vst_slots)
        if (stage.wet) stage.bridge->responses.release();
    rack_mix = mix_target;
    for (unsigned i = 0; i < effect_rack::count; ++i)
        rack_parameters[i] = audio_rack.slots[i].parameters;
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

void restore_hardware_ports(jack_client_t* client)
{
    const char* home = std::getenv("HOME");
    const char* profile = std::getenv("KLANGKERN_DEVICE_PROFILE");
    if (!hardware_settings.load(home, profile)) {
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

const char* save_hardware_port(jack_client_t* client, bool capture, unsigned channel, const std::string& target)
{
    auto* port = capture ? inputs[channel] : outputs[channel];
    const unsigned direction = capture ? JackPortIsOutput : JackPortIsInput;
    const auto previous_connections = hardware_ports::connections(client, port, direction);
    if (const auto* reason = hardware_ports::select(client, port, direction, target))
        return reason;

    // The API owns the unified configuration in launcher-managed sessions.
    if (std::getenv("KLANGKERN_PORT_PROFILE"))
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
    return "hardware_settings_write_failed";
}

const char* pcm_bits(const char* variable)
{
    const auto* bits = std::getenv(variable);
    if (bits && (std::strcmp(bits, "16") == 0 || std::strcmp(bits, "24") == 0 || std::strcmp(bits, "32") == 0))
        return bits;
    return "null";
}

std::string status_json(jack_client_t* client)
{
    std::ostringstream json;
    json << "{\"sampleRate\":" << jack_get_sample_rate(client)
         << ",\"bufferSize\":" << jack_get_buffer_size(client)
         << ",\"captureBits\":" << pcm_bits("KLANGKERN_CAPTURE_BITS")
         << ",\"playbackBits\":" << pcm_bits("KLANGKERN_PLAYBACK_BITS")
         << ",\"xruns\":" << xruns.load()
         << ",\"deviceProfile\":";
    if (const auto* profile = std::getenv("KLANGKERN_DEVICE_PROFILE"))
        hardware_ports::write_name(json, profile);
    else
        json << "null";
    json << ",\"capturePorts\":";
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
             << ",\"effect\":" << (saturation[channel].load() ? 1 : 0)
             << ",\"effectDrive\":" << saturation_drive[channel].load()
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

    json << "],\"effectRack\":";
    rack.write(json, rack_revision);
    json << ",\"effectPlugins\":";
    static const std::string plugin_catalog = [] {
        std::ostringstream catalog;
        internal_plugins::write_catalog(catalog);
        return catalog.str();
    }();
    json << plugin_catalog;
    json << ",\"vst3AvailableKinds\":[";
    bool first_worker = true;
    for (const auto& worker : vst_workers) {
        if (!worker.bridge->available()) continue;
        if (!first_worker) json << ',';
        first_worker = false;
        json << worker.kind;
    }
    json << ']';
    json << ",\"vst3UnavailableSlots\":[";
    bool first_unavailable = true;
    for (unsigned i = 0; i < effect_rack::count; ++i) {
        const auto& effect = rack.slots[i];
        if (!internal_plugins::is_external(effect.kind) ||
            (effect.worker && vst_workers[effect.worker - 1].bridge->available())) continue;
        if (!first_unavailable) json << ',';
        first_unavailable = false;
        json << i + 1;
    }
    json << ']';
    json << '}';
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
    constexpr auto unavailable = "{\"ok\":false,\"reason\":\"channel_unavailable\"}";

    std::istringstream command(line);
    std::string operation, extra;
    command >> operation;

    if (operation == "status")
        return (command >> extra) ? invalid : status_json(client);

    if (operation == "rackPlugins") {
        unsigned revision;
        effect_rack::Rack next;
        if (!(command >> revision) || !next.read(command))
            return "{\"ok\":false,\"reason\":\"invalid_rack\"}";
        if (revision != rack_revision)
            return "{\"ok\":false,\"reason\":\"stale_rack\"}";
        if (!assign_workers(next, rack, true))
            return "{\"ok\":false,\"reason\":\"vst3_unavailable\"}";
        std::array<bool, channel_count> changed{};
        for (unsigned output = 0; output < channel_count; ++output) {
            changed[output] = !rack.same_path(next, output);
            if (changed[output] && !output_is_settled_muted(output))
                return "{\"ok\":false,\"reason\":\"output_active\"}";
        }
        rack = next;
        const unsigned version = rack_exchange.publish(rack);
        for (unsigned output = 0; output < channel_count; ++output)
            if (changed[output])
                topology_versions[output].store(version);
        return "{\"ok\":true,\"revision\":" + std::to_string(++rack_revision) + "}";
    }

    int id;
    if (!(command >> id))
        return invalid;
    const bool input_control = operation == "gain" || operation == "capturePort";
    if (id < first_channel || id > static_cast<int>(channel_count)
        || !hardware_ports::has_channel(client, input_control ? JackPortIsOutput : JackPortIsInput, id))
        return unavailable;

    const auto channel = static_cast<unsigned>(id - first_channel);
    if (operation == "capturePort" || operation == "playbackPort") {
        const bool capture = operation == "capturePort";
        if (capture) {
            for (unsigned output = 0; output < channel_count; ++output) {
                if ([&] {
                    const auto route = rack.routes[output];
                    effect_rack::Plan plan;
                    if (route == effect_rack::disconnected) return false;
                    if (route == 0) return sources[output].load() == channel + first_channel;
                    return rack.resolve(route, plan) && (plan.inputs & effect_rack::source_bit(channel + first_channel));
                }() && !output_is_settled_muted(output))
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
        if (const auto* reason = save_hardware_port(client, capture, channel, target))
            return std::string("{\"ok\":false,\"reason\":\"") + reason + "\"}";
        return success;
    }
    if (operation == "source") {
        int source;
        if (!(command >> source) || (command >> extra))
            return invalid;
        if (source < disconnected_source || source > static_cast<int>(channel_count)
            || (source != disconnected_source && !hardware_ports::has_channel(client, JackPortIsOutput, source)))
            return unavailable;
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
    } else if (operation == "effect" && (value == 0 || value == 1)) {
        saturation[channel] = value == 1;
    } else if (operation == "effectDrive" && value >= 0.f && value <= max_saturation_drive) {
        saturation_drive[channel] = value;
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
        saturation_drive[channel] = default_saturation_drive;
        applied_drive[channel] = default_saturation_drive;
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

template <typename Value, typename Apply>
void restore_patch(const char* variable, Apply apply)
{
    const auto* patch = std::getenv(variable);
    if (!patch)
        return;

    std::istringstream routes(patch);
    std::string line;
    while (std::getline(routes, line)) {
        std::istringstream route(line);
        unsigned output;
        Value value;
        std::string extra;
        if (!(route >> output >> value) || (route >> extra)
            || output < first_channel || output > channel_count)
            continue;
        apply(output - first_channel, value);
    }
}

// The control loop handles one request at a time outside the audio callback.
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
    restore_patch<unsigned>("KLANGKERN_MIXER_PATCH", [](unsigned channel, unsigned source) {
        if (source <= channel_count)
            sources[channel].store(source, std::memory_order_relaxed);
    });
    restore_patch<unsigned>("KLANGKERN_EFFECTS_PATCH", [](unsigned channel, unsigned enabled) {
        if (enabled <= 1) {
            saturation[channel].store(enabled == 1, std::memory_order_relaxed);
            saturation_mix[channel] = static_cast<float>(enabled);
        }
    });
    restore_patch<float>("KLANGKERN_EFFECT_DRIVE", [](unsigned channel, float drive) {
        if (drive >= 0.f && drive <= max_saturation_drive) {
            saturation_drive[channel].store(drive, std::memory_order_relaxed);
            applied_drive[channel] = drive;
        }
    });
    if (const auto* catalog = std::getenv("KLANGKERN_VST3_CATALOG")) {
        std::istringstream input(catalog);
        internal_plugins::load_external(input);
    }
    if (const auto* workers = std::getenv("KLANGKERN_VST3_WORKERS")) {
        std::istringstream input(workers);
        unsigned kind;
        int to_worker, from_worker;
        while (input >> kind >> to_worker >> from_worker) {
            if (!internal_plugins::is_external(kind) || !internal_plugins::find(kind)
                || to_worker <= STDERR_FILENO || from_worker <= STDERR_FILENO || to_worker == from_worker)
                continue;
            try {
                vst_workers.push_back({kind, std::make_unique<vst3::RackBridge>(to_worker, from_worker)});
            } catch (const std::exception& error) {
                std::fprintf(stderr, "VST3 worker disabled: %s\n", error.what());
                close(to_worker);
                close(from_worker);
            }
        }
    }
    if (const auto* saved_rack = std::getenv("KLANGKERN_EFFECT_RACK_PLUGINS")) {
        std::istringstream settings(saved_rack);
        effect_rack::Rack restored;
        if (restored.read(settings)) {
            assign_workers(restored, rack, false);
            rack = restored;
            rack_exchange.publish(rack);
        }
    }
    if (jack_activate(client) != 0) {
        jack_client_close(client);
        return 1;
    }

    restore_hardware_ports(client);
    const int result = run_control_socket(argv[1], running, [client](const std::string& line) { return handle_command(line, client); });
    jack_client_close(client);
    vst_workers.clear();
    return result;
}
