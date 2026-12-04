#include "../runtime/engine.hpp"
#include "../routing/hardware_ports.hpp"
#include <algorithm>
#include <cstdlib>
#include <string_view>

namespace klangkern {
using namespace engine_config;

namespace {
unsigned pcm_bits(const char* variable)
{
    const auto* bits = std::getenv(variable);
    if (!bits) return 0;
    for (unsigned supported : supported_pcm_bits)
        if (std::to_string(supported) == bits) return supported;
    return 0;
}

} // namespace

void Engine::write_rack(wire::Rack& message) const
{
    message.set_revision(rack_revision);
    for (const auto& slot : rack.slots) {
        auto* entry = message.add_slots();
        entry->set_kind(slot.kind);
        entry->set_sources(slot.sources.legacy_mask());
        auto extended = slot.sources & ~effect_rack::Sources{effect_rack::legacy_source_mask};
        while (const auto source = extended.take_first()) entry->add_extended_sources(source);
        if (slot.right_sources != effect_rack::mirrored_input) {
            entry->set_right_sources(slot.right_sources.legacy_mask());
            extended = slot.right_sources & ~effect_rack::Sources{effect_rack::legacy_source_mask};
            while (const auto source = extended.take_first()) entry->add_extended_right_sources(source);
        }
        entry->set_bypass(slot.bypass);
        entry->set_wet(slot.wet);
        if (slot.color_hue != effect_rack::unset_hue)
            entry->set_color_hue(slot.color_hue);
        entry->mutable_parameters()->Add(slot.parameters.begin(), slot.parameters.begin() + slot.parameter_count);
    }
    message.mutable_routes()->Add(rack.routes.begin(), rack.routes.end());
}

wire::Reply Engine::status_reply(jack_client_t* client)
{
    wire::Reply reply;
    auto& status = *reply.mutable_status();
    status.set_sample_rate(jack_get_sample_rate(client));
    status.set_buffer_size(jack_get_buffer_size(client));
    if (const auto bits = pcm_bits(capture_bits_env)) status.set_capture_bits(bits);
    if (const auto bits = pcm_bits(playback_bits_env)) status.set_playback_bits(bits);
    status.set_xruns(xruns.load());
    if (const auto* profile = std::getenv(device_profile_env)) status.set_device_profile(profile);

    auto set_ports = [&](auto direction, auto& ports) {
        const auto** names = jack_get_ports(client, nullptr, JACK_DEFAULT_AUDIO_TYPE, direction | JackPortIsPhysical);
        for (auto current = names; current && *current; ++current) *ports.Add() = *current;
        jack_free(names);
    };
    set_ports(JackPortIsOutput, *status.mutable_capture_ports());
    set_ports(JackPortIsInput, *status.mutable_playback_ports());
    // Reuse the physical port lists rather than looking up each connected
    // port's JACK metadata again for every channel.
    const auto set_connections = [](jack_port_t* mixer_port, const auto& physical_ports,
                                     const auto& on_match) {
        const auto** names = jack_port_get_connections(mixer_port);
        for (auto current = names; current && *current; ++current) {
            const std::string_view name = *current;
            if (std::find(physical_ports.begin(), physical_ports.end(), name) != physical_ports.end())
                on_match(*current);
        }
        jack_free(names);
    };
    const unsigned solo = solo_mask.load(std::memory_order_relaxed);
    for (unsigned channel = 0; channel < channel_count; ++channel) {
        auto* entry = status.add_channels();
        entry->set_id(channel + first_channel);
        entry->set_gain(gains[channel].load());
        entry->set_volume(volumes[channel].load());
        entry->set_mute(mutes[channel].load());
        entry->set_solo((solo & (1u << channel)) != 0);
        entry->set_source(sources[channel].load());
        entry->set_input_peak(input_peaks[channel].load());
        entry->set_peak(output_peaks[channel].load());
        const auto& eq = eq_decibels[channel];
        entry->set_low(eq[ThreeBandEqualizer::low_band]);
        entry->set_mid(eq[ThreeBandEqualizer::mid_band]);
        entry->set_high(eq[ThreeBandEqualizer::high_band]);
        const auto playback = hardware_ports::playback_name(channel + first_channel);
        set_connections(inputs[channel], status.capture_ports(), [&](const char* name) {
            if (entry->capture_port().empty()) entry->set_capture_port(name);
        });
        set_connections(outputs[channel], status.playback_ports(), [&](const char* name) {
            if (entry->playback_port().empty()) entry->set_playback_port(name);
            if (playback == name) entry->set_physical_connected(true);
        });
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
        for (unsigned kind = effect_rack::empty + 1; kind < internal_plugins::plugins.size(); ++kind)
            add(kind, internal_plugins::plugins[kind]);
        for (const auto& plugin : internal_plugins::external_plugins)
            add(plugin.kind, plugin.definition);
        return result;
    }();
    status.mutable_effect_plugins()->CopyFrom(catalog);
    if (worker_socket.empty()) {
        for (const auto& worker : vst_workers)
            if (worker.bridge->available()) status.add_vst3_available_kinds(worker.kind);
    } else {
        for (const auto& plugin : internal_plugins::external_plugins) {
            unsigned available = vst3_instances_per_class;
            for (unsigned slot = 0; slot < effect_rack::count && available; ++slot) {
                const auto& bridge = rack_resources->bridges[slot];
                if (rack.slots[slot].kind == plugin.kind && (!bridge || !bridge->available() || bridge->processing_failed()))
                    --available;
            }
            for (unsigned instance = 0; instance < available; ++instance) status.add_vst3_available_kinds(plugin.kind);
        }
    }
    for (unsigned i = 0; i < effect_rack::count; ++i) {
        const auto& effect = rack.slots[i];
        const auto& bridge = rack_resources->bridges[i];
        if (internal_plugins::is_external(effect.kind) &&
            (!bridge || !bridge->available() || bridge->processing_failed()))
            status.add_vst3_unavailable_slots(i + 1);
    }
    return reply;
}
}
