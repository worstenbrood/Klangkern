#include "../runtime/engine.hpp"
#include "../routing/hardware_ports.hpp"
#include <algorithm>
#include <cmath>
#include <cstring>
#include <thread>

namespace klangkern {
using namespace engine_config;

bool Engine::output_is_settled_muted(unsigned channel)
{
    return mutes[channel].load()
        && settled_mute_generations[channel].load(std::memory_order_acquire) == mute_generations[channel].load();
}

bool Engine::begin_patch_fade(unsigned outputs)
{
    if (!outputs) return true;
    const auto request = patch_fade.begin(outputs);
    const auto deadline = std::chrono::steady_clock::now() + patch_fade_timeout;
    while (running_.load(std::memory_order_relaxed) && std::chrono::steady_clock::now() < deadline) {
        if (patch_fade.ready(request)) return true;
        std::this_thread::sleep_for(patch_fade_poll_interval);
    }
    patch_fade.end();
    return false;
}

namespace {
constexpr std::array eq_bands{wire::CONTROL_LOW, wire::CONTROL_MID, wire::CONTROL_HIGH};
static_assert(eq_bands.size() == ThreeBandEqualizer::band_count);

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
    if (std::strcmp(reason, hardware_ports::playback_unavailable) == 0) return wire::ERROR_PLAYBACK_UNAVAILABLE;
    if (std::strcmp(reason, hardware_ports::port_unavailable) == 0) return wire::ERROR_HARDWARE_PORT_UNAVAILABLE;
    if (std::strcmp(reason, hardware_ports::settings_write_failed) == 0) return wire::ERROR_HARDWARE_SETTINGS_WRITE_FAILED;
    return wire::ERROR_JACK_CONNECTION_FAILED;
}

} // namespace

wire::Reply Engine::update_rack(const wire::Rack& message)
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
        if (slot.sources() & ~effect_rack::legacy_source_mask)
            return control_result(wire::ERROR_INVALID_RACK);
        target.sources = slot.sources();
        for (const auto source : slot.extended_sources()) {
            if (source <= effect_rack::legacy_mask_width || !effect_rack::is_source(source))
                return control_result(wire::ERROR_INVALID_RACK);
            target.sources.add(source);
        }
        if (slot.has_color_hue()) {
            if (slot.color_hue() >= effect_rack::hue_count)
                return control_result(wire::ERROR_INVALID_RACK);
            target.color_hue = slot.color_hue();
        }
        if (slot.has_right_sources()) {
            if (slot.right_sources() & ~effect_rack::legacy_source_mask)
                return control_result(wire::ERROR_INVALID_RACK);
            target.right_sources = slot.right_sources();
            for (const auto source : slot.extended_right_sources()) {
                if (source <= effect_rack::legacy_mask_width || !effect_rack::is_source(source))
                    return control_result(wire::ERROR_INVALID_RACK);
                target.right_sources.add(source);
            }
        } else if (slot.extended_right_sources_size()) {
            return control_result(wire::ERROR_INVALID_RACK);
        }
        target.parameter_count = slot.parameters_size();
        std::copy(slot.parameters().begin(), slot.parameters().end(), target.parameters.begin());
    }
    for (unsigned i = 0; i < channel_count; ++i) next.routes[i] = message.routes(i);
    next.assign_missing_colors();
    if (!next.valid()) return control_result(wire::ERROR_INVALID_RACK);
    if (message.revision() != rack_revision) return control_result(wire::ERROR_STALE_RACK);
    std::unique_ptr<RackResources> resources;
    try {
        resources = std::make_unique<RackResources>();
        if (!assign_workers(next, *resources, true)) return control_result(wire::ERROR_VST3_UNAVAILABLE);
        for (unsigned slot = 0; slot < effect_rack::count; ++slot)
            if (const auto& bridge = resources->bridges[slot])
                resources->plugin_latencies[slot] = bridge->plugin_latency();
        size_history(next, *resources);
        retired_racks.reserve(retired_racks.size() + 1);
    } catch (const std::bad_alloc&) {
        return control_result(wire::ERROR_RACK_RESOURCES_UNAVAILABLE);
    }
    unsigned changed = 0;
    unsigned fading = 0;
    for (unsigned output = 0; output < channel_count; ++output)
        if (!rack.same_path(next, output)) {
            changed |= 1u << output;
            if (!output_is_settled_muted(output)) fading |= 1u << output;
        }
    if (!begin_patch_fade(fading)) return control_result(wire::ERROR_MUTE_PENDING);
    rack = next;
    const unsigned version = publish_rack(std::move(resources));
    update_worker_assignments();
    for (unsigned output = 0; output < channel_count; ++output)
        if (PatchFade<channel_count>::includes(changed, output)) topology_versions[output].store(version);
    if (fading) patch_fade.end();
    auto reply = control_result();
    reply.mutable_ack()->set_revision(++rack_revision);
    return reply;
}

bool Engine::uses_input(unsigned output, unsigned input)
{
    const auto route = rack.routes[output];
    if (route == effect_rack::disconnected) return false;
    if (route == 0) return sources[output].load() == input;
    effect_rack::Plan plan;
    return rack.resolve(route, plan) && (plan.inputs & effect_rack::source_bit(input));
}

wire::Error Engine::update_channel(const wire::ChannelUpdate& command, jack_client_t* client)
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
            std::any_of(target.begin(), target.end(), [](unsigned char ch) { return ch < ascii_control_limit || ch == ascii_delete; }))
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
        if (source == sources[channel].load()) return ERROR_NONE;
        const unsigned fading = rack.routes[channel] == 0 && !output_is_settled_muted(channel) ? 1u << channel : 0;
        if (!begin_patch_fade(fading)) return ERROR_MUTE_PENDING;
        sources[channel].store(source);
        if (fading) patch_fade.end();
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
    default:
        break;
    }

    const float value = command.level();
    if (!command.has_level() || !std::isfinite(value)) return invalid;
    if (operation == CONTROL_GAIN && value >= minimum_gain && value <= maximum_gain)
        gains[channel] = value;
    else if (operation == CONTROL_VOLUME && value >= minimum_volume && value <= maximum_volume)
        volumes[channel] = value;
    else {
        const auto band = std::find(eq_bands.begin(), eq_bands.end(), operation);
        if (band == eq_bands.end() || value < minimum_eq_db || value > maximum_eq_db) return invalid;
        const auto index = static_cast<unsigned>(band - eq_bands.begin());
        eq_decibels[channel][index] = value;
        eq_gains[channel][index].store(std::pow(decibel_base, value / amplitude_db_scale), std::memory_order_relaxed);
    }
    return ERROR_NONE;
}

wire::Reply Engine::handle_command(const wire::Request& request, jack_client_t* client)
{
    if (request.has_status()) return status_reply(client);
    if (request.has_rack()) return update_rack(request.rack());
    if (request.has_vst3_catalog()) return update_vst3_catalog(request.vst3_catalog());
    if (request.has_channel()) return control_result(update_channel(request.channel(), client));
    return control_result(wire::ERROR_INVALID_REQUEST);
}
}
