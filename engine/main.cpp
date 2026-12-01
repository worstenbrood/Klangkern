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
constexpr float maximum_volume = 1.4125375446f; // 10^(3 dB / 20)
constexpr float unity_gain = 1.f;
constexpr float unity_volume = 1.f;
constexpr float minimum_eq_db = -12.f;
constexpr float maximum_eq_db = 12.f;
constexpr float amplitude_db_scale = 20.f;
constexpr std::array eq_bands{klangkern::control::CONTROL_LOW, klangkern::control::CONTROL_MID, klangkern::control::CONTROL_HIGH};
constexpr std::size_t maximum_hardware_port_bytes = 512;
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
        mix_target[i] = slot.kind && !slot.bypass && !plugin_bypassed ? slot.wet : 0.f;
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

unsigned pcm_bits(const char* variable)
{
    const auto* bits = std::getenv(variable);
    if (!bits) return 0;
    for (unsigned supported : {16u, 24u, 32u})
        if (std::to_string(supported) == bits) return supported;
    return 0;
}

namespace wire = klangkern::control;

void write_rack(wire::Rack& message)
{
    message.set_revision(rack_revision);
    for (const auto& slot : rack.slots) {
        auto* entry = message.add_slots();
        entry->set_kind(slot.kind);
        entry->set_sources(slot.sources);
        entry->set_bypass(slot.bypass);
        entry->set_wet(slot.wet);
        entry->mutable_parameters()->Add(slot.parameters.begin(), slot.parameters.begin() + slot.parameter_count);
    }
    message.mutable_routes()->Add(rack.routes.begin(), rack.routes.end());
}

wire::Reply status_reply(jack_client_t* client)
{
    wire::Reply reply;
    auto& status = *reply.mutable_status();
    status.set_sample_rate(jack_get_sample_rate(client));
    status.set_buffer_size(jack_get_buffer_size(client));
    if (const auto bits = pcm_bits("KLANGKERN_CAPTURE_BITS")) status.set_capture_bits(bits);
    if (const auto bits = pcm_bits("KLANGKERN_PLAYBACK_BITS")) status.set_playback_bits(bits);
    status.set_xruns(xruns.load());
    if (const auto* profile = std::getenv("KLANGKERN_DEVICE_PROFILE")) status.set_device_profile(profile);

    auto set_ports = [&](auto direction, auto& ports) {
        const auto** names = jack_get_ports(client, nullptr, JACK_DEFAULT_AUDIO_TYPE, direction | JackPortIsPhysical);
        for (auto current = names; current && *current; ++current) *ports.Add() = *current;
        jack_free(names);
    };
    set_ports(JackPortIsOutput, *status.mutable_capture_ports());
    set_ports(JackPortIsInput, *status.mutable_playback_ports());
    const unsigned solo = solo_mask.load(std::memory_order_relaxed);
    for (unsigned channel = 0; channel < channel_count; ++channel) {
        auto* entry = status.add_channels();
        entry->set_id(channel + first_channel);
        entry->set_gain(gains[channel].load());
        entry->set_volume(volumes[channel].load());
        entry->set_mute(mutes[channel].load());
        entry->set_solo((solo & (1u << channel)) != 0);
        entry->set_source(sources[channel].load());
        entry->set_effect(saturation[channel].load() ? 1 : 0);
        entry->set_effect_drive(saturation_drive[channel].load());
        entry->set_input_peak(input_peaks[channel].load());
        entry->set_peak(output_peaks[channel].load());
        const auto& eq = eq_decibels[channel];
        entry->set_low(eq[0]);
        entry->set_mid(eq[1]);
        entry->set_high(eq[2]);
        const auto playback = playback_port_name(channel);
        if (is_physical_playback(client, playback))
            entry->set_physical_connected(jack_port_connected_to(outputs[channel], playback.c_str()) != 0);
        const auto capture_ports = hardware_ports::connections(client, inputs[channel], JackPortIsOutput);
        const auto playback_ports = hardware_ports::connections(client, outputs[channel], JackPortIsInput);
        if (!capture_ports.empty()) entry->set_capture_port(capture_ports.front());
        if (!playback_ports.empty()) entry->set_playback_port(playback_ports.front());
    }
    write_rack(*status.mutable_effect_rack());
    static const auto catalog = [] {
        google::protobuf::RepeatedPtrField<wire::Plugin> result;
        auto add = [&](unsigned kind, const internal_plugins::Plugin& plugin) {
            auto* entry = result.Add();
            entry->set_kind(kind);
            entry->set_id(plugin.id);
            entry->set_name(plugin.name);
            entry->set_format(internal_plugins::is_external(kind) ? "vst3" : "internal");
            auto set_bus = [](auto* target, const auto& bus) {
                target->set_name(bus.name);
                target->set_channels(bus.channels);
            };
            set_bus(entry->add_inputs(), plugin.input);
            set_bus(entry->add_outputs(), plugin.output);
            for (unsigned i = 0; i < plugin.parameter_count; ++i) {
                const auto& param = plugin.parameters[i];
                auto* value = entry->add_parameters();
                value->set_id(param.id);
                value->set_name(param.name);
                value->set_type(param.type == internal_plugins::Type::Float ? "float"
                    : param.type == internal_plugins::Type::Integer ? "integer" : "boolean");
                value->set_min(param.min);
                value->set_max(param.max);
                value->set_default_value(param.initial);
                value->set_step(param.step);
                value->set_unit(param.unit);
                value->set_host_bypass(param.host_bypass);
            }
        };
        for (unsigned kind = 1; kind < internal_plugins::plugins.size(); ++kind)
            add(kind, internal_plugins::plugins[kind]);
        for (const auto& plugin : internal_plugins::external_plugins)
            add(plugin.kind, plugin.definition);
        return result;
    }();
    status.mutable_effect_plugins()->CopyFrom(catalog);
    for (const auto& worker : vst_workers)
        if (worker.bridge->available()) status.add_vst3_available_kinds(worker.kind);
    for (unsigned i = 0; i < effect_rack::count; ++i) {
        const auto& effect = rack.slots[i];
        if (internal_plugins::is_external(effect.kind) &&
            (!effect.worker || !vst_workers[effect.worker - 1].bridge->available()))
            status.add_vst3_unavailable_slots(i + 1);
    }
    return reply;
}

bool output_is_settled_muted(unsigned channel)
{
    return mutes[channel].load()
        && settled_mute_generations[channel].load(std::memory_order_acquire) == mute_generations[channel].load();
}

wire::Reply control_result(wire::Error error = wire::ERROR_NONE)
{
    wire::Reply reply;
    if (error == wire::ERROR_NONE) reply.mutable_ack();
    else reply.set_error(error);
    return reply;
}

wire::Error hardware_error(const char* reason)
{
    if (!reason) return wire::ERROR_NONE;
    if (std::strcmp(reason, "playback_unavailable") == 0) return wire::ERROR_PLAYBACK_UNAVAILABLE;
    if (std::strcmp(reason, "hardware_port_unavailable") == 0) return wire::ERROR_HARDWARE_PORT_UNAVAILABLE;
    if (std::strcmp(reason, "hardware_settings_write_failed") == 0) return wire::ERROR_HARDWARE_SETTINGS_WRITE_FAILED;
    return wire::ERROR_JACK_CONNECTION_FAILED;
}

wire::Reply update_rack(const wire::Rack& message)
{
    if (message.slots_size() != effect_rack::count || message.routes_size() != channel_count)
        return control_result(wire::ERROR_INVALID_RACK);
    effect_rack::Rack next;
    for (unsigned i = 0; i < effect_rack::count; ++i) {
        const auto& slot = message.slots(i);
        if (slot.parameters_size() > internal_plugins::max_parameters)
            return control_result(wire::ERROR_INVALID_RACK);
        auto& target = next.slots[i];
        target.kind = slot.kind();
        target.bypass = slot.bypass();
        target.wet = slot.has_wet() ? slot.wet() : effect_rack::fully_wet;
        target.sources = slot.sources();
        target.parameter_count = slot.parameters_size();
        std::copy(slot.parameters().begin(), slot.parameters().end(), target.parameters.begin());
        next.routes[i] = message.routes(i);
    }
    if (!next.valid()) return control_result(wire::ERROR_INVALID_RACK);
    if (message.revision() != rack_revision) return control_result(wire::ERROR_STALE_RACK);
    if (!assign_workers(next, rack, true)) return control_result(wire::ERROR_VST3_UNAVAILABLE);
    std::array<bool, channel_count> changed{};
    for (unsigned output = 0; output < channel_count; ++output) {
        changed[output] = !rack.same_path(next, output);
        if (changed[output] && !output_is_settled_muted(output))
            return control_result(wire::ERROR_OUTPUT_ACTIVE);
    }
    rack = next;
    const unsigned version = rack_exchange.publish(rack);
    for (unsigned output = 0; output < channel_count; ++output)
        if (changed[output]) topology_versions[output].store(version);
    auto reply = control_result();
    reply.mutable_ack()->set_revision(++rack_revision);
    return reply;
}

bool uses_input(unsigned output, unsigned input)
{
    const auto route = rack.routes[output];
    if (route == effect_rack::disconnected) return false;
    if (route == 0) return sources[output].load() == input;
    effect_rack::Plan plan;
    return rack.resolve(route, plan) && (plan.inputs & effect_rack::source_bit(input));
}

wire::Error update_channel(const wire::ChannelUpdate& command, jack_client_t* client)
{
    using namespace wire;
    constexpr auto invalid = ERROR_INVALID_REQUEST;
    const auto operation = command.control();
    const auto id = command.channel();
    const bool input_control = operation == CONTROL_GAIN || operation == CONTROL_CAPTURE_PORT;
    if (id < first_channel || id > channel_count
        || !hardware_ports::has_channel(client, input_control ? JackPortIsOutput : JackPortIsInput, id))
        return ERROR_CHANNEL_UNAVAILABLE;
    const unsigned channel = id - first_channel;
    switch (operation) {
    case CONTROL_CAPTURE_PORT:
    case CONTROL_PLAYBACK_PORT: {
        const auto& target = command.port();
        if (!command.has_port() || target.size() > maximum_hardware_port_bytes ||
            std::any_of(target.begin(), target.end(), [](unsigned char ch) { return ch < 32 || ch == 127; }))
            return invalid;
        const bool capture = operation == CONTROL_CAPTURE_PORT;
        if (capture) {
            for (unsigned output = 0; output < channel_count; ++output)
                if (uses_input(output, id) && !output_is_settled_muted(output)) return ERROR_CAPTURE_IN_USE;
        } else if (!output_is_settled_muted(channel)) {
            return ERROR_OUTPUT_ACTIVE;
        }
        return hardware_error(save_hardware_port(client, capture, channel, target));
    }
    case CONTROL_SOURCE: {
        const auto source = command.selection();
        if (!command.has_selection()) return invalid;
        if (source > channel_count || (source && !hardware_ports::has_channel(client, JackPortIsOutput, source)))
            return ERROR_CHANNEL_UNAVAILABLE;
        if (!mutes[channel].load()) return ERROR_OUTPUT_ACTIVE;
        sources[channel].store(source);
        return ERROR_NONE;
    }
    case CONTROL_PHYSICAL:
        if (!command.has_enabled()) return invalid;
        if (!mutes[channel].load()) return ERROR_OUTPUT_ACTIVE;
        if (!output_is_settled_muted(channel)) return ERROR_MUTE_PENDING;
        return hardware_error(set_physical_playback(client, channel, command.enabled()));
    case CONTROL_MUTE:
        if (!command.has_enabled()) return invalid;
        if (mutes[channel].load() != command.enabled()) {
            mutes[channel].store(command.enabled(), std::memory_order_relaxed);
            mute_generations[channel].fetch_add(1, std::memory_order_release);
        }
        return ERROR_NONE;
    case CONTROL_SOLO: {
        if (!command.has_enabled()) return invalid;
        const unsigned bit = 1u << channel;
        const unsigned solo = solo_mask.load(std::memory_order_relaxed);
        solo_mask.store(command.enabled() ? solo | bit : solo & ~bit, std::memory_order_relaxed);
        return ERROR_NONE;
    }
    case CONTROL_EFFECT:
        if (!command.has_selection() || command.selection() > 1) return invalid;
        saturation[channel] = command.selection() != 0;
        return ERROR_NONE;
    default:
        break;
    }

    const float value = command.level();
    if (!command.has_level() || !std::isfinite(value)) return invalid;
    if (operation == CONTROL_GAIN && value >= minimum_gain && value <= maximum_gain)
        gains[channel] = value;
    else if (operation == CONTROL_VOLUME && value >= minimum_volume && value <= maximum_volume)
        volumes[channel] = value;
    else if (operation == CONTROL_EFFECT_DRIVE && value >= 0.f && value <= max_saturation_drive)
        saturation_drive[channel] = value;
    else {
        const auto band = std::find(eq_bands.begin(), eq_bands.end(), operation);
        if (band == eq_bands.end() || value < minimum_eq_db || value > maximum_eq_db) return invalid;
        const auto index = static_cast<unsigned>(band - eq_bands.begin());
        eq_decibels[channel][index] = value;
        eq_gains[channel][index].store(std::pow(10.f, value / amplitude_db_scale), std::memory_order_relaxed);
    }
    return ERROR_NONE;
}

wire::Reply handle_command(const wire::Request& request, jack_client_t* client)
{
    if (request.has_status()) return status_reply(client);
    if (request.has_rack()) return update_rack(request.rack());
    if (request.has_channel()) return control_result(update_channel(request.channel(), client));
    return control_result(wire::ERROR_INVALID_REQUEST);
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
    const int result = run_control_socket(argv[1], running, [client](const wire::Request& request) { return handle_command(request, client); });
    jack_client_close(client);
    vst_workers.clear();
    return result;
}
