#include "engine.hpp"
#include "../dsp/dsp.hpp"
#include <cmath>

namespace klangkern {
using namespace engine_config;

// JACK owns the buffers. The callback never allocates, performs IPC, or waits.
int Engine::process(jack_nframes_t frame_count) noexcept
{
    const unsigned patch_request = patch_fade.snapshot();
    const unsigned solo = solo_mask.load(std::memory_order_relaxed);
    RackHistory::Inputs input_buffers{};
    RackHistory::Gains input_gains{};
    const auto sequence = vst_sequence++;
    const bool frame_size_changed = previous_frame_count != frame_count;
    if (frame_size_changed) current_frame_count.store(frame_count, std::memory_order_relaxed);
    previous_frame_count = frame_count;
    const bool buffered = frame_count && frame_count <= vst3::maximum_frames;
    auto& history = rack_history;
    const bool rack_changed = rack_exchange.read(next_rack, audio_rack_version, &audio_resources);
    history.use(audio_resources->history);
    history.begin(frame_count);
    if (rack_changed) {
        const auto previously_active = rack_order.visited;
        rack_order = {};
        for (unsigned output = 0; output < channel_count; ++output) {
            auto& plan = rack_plans[output];
            plan = {};
            const auto route = next_rack.routes[output];
            if (route && route != effect_rack::disconnected) {
                next_rack.resolve(route, plan);
                next_rack.resolve(route, rack_order);
            }
        }
        for (const auto& slot : vst_slots)
            if (slot.bridge) slot.bridge->set_active(false);
        for (unsigned i = 0; i < effect_rack::count; ++i) {
            const auto& effect = next_rack.slots[i];
            audio_plugins[i] = internal_plugins::find(effect.kind);
            auto& stage = vst_slots[i];
            auto* next_bridge = audio_resources->bridges[i].get();
            const auto source = effect_rack::left_source(i);
            const bool reactivated = (rack_order.visited & ~previously_active & effect_rack::slot_bit(i)) != 0;
            if (next_bridge != stage.bridge)
                stage.wet_paused = false;
            if (reactivated || next_bridge != stage.bridge || !next_rack.same_effect_path(audio_rack, source)) {
                history.invalidate(source);
                history.invalidate(effect_rack::right_source(i));
                stage.first_sequence = sequence;
            }
            stage.bridge = next_bridge;
            stage.transport_active = false;
        }
        audio_rack = next_rack;
    }

    effect_rack::SlotMask changed_latency = 0;
    for (unsigned i = 0; i < vst_slots.size(); ++i) {
        auto& stage = vst_slots[i];
        const unsigned latency = audio_resources->plugin_latencies[i];
        if (stage.plugin_latency != latency) {
            stage.plugin_latency = latency;
            changed_latency |= effect_rack::slot_bit(i);
        }
    }
    if (rack_changed || frame_size_changed || changed_latency) {
        unsigned required_history = 0;
        effect_rack::Sources changed_sources;
        auto reachable_sources = rack_order.inputs;
        for (unsigned i = 0; i < rack_order.size; ++i) {
            const unsigned slot = rack_order.slots[i];
            auto& stage = vst_slots[slot];
            const auto sources = audio_rack.slots[slot].input_sources();
            const auto left = effect_rack::left_source(slot);
            const auto right = effect_rack::right_source(slot);
            stage.input_delay = RackHistory::input_delay(rack_delays, sources);
            const unsigned output_delay = stage.input_delay + (stage.bridge && buffered
                ? vst3::latency_blocks * frame_count + stage.plugin_latency : 0);
            const bool upstream_changed = (sources & changed_sources) != 0;
            if (upstream_changed || (changed_latency & effect_rack::slot_bit(slot))) {
                history.invalidate(left);
                history.invalidate(right);
                changed_sources |= effect_rack::source_bit(left) | effect_rack::source_bit(right);
                if (upstream_changed) stage.first_sequence = sequence;
            }
            if (output_delay)
                required_history |= (sources & rack_order.inputs).legacy_mask();
            rack_delays[left - 1] = output_delay;
            rack_delays[right - 1] = output_delay;
            stage.has_input = static_cast<bool>(sources & reachable_sources);
            if (stage.has_input)
                reachable_sources |= effect_rack::source_bit(left) | effect_rack::source_bit(right);
        }
        for (unsigned changed = history_inputs ^ required_history; changed; changed &= changed - 1)
            history.invalidate(__builtin_ctz(changed) + first_channel);
        history_inputs = required_history;
    }
    if (frame_size_changed)
        for (auto& stage : vst_slots) stage.first_sequence = sequence;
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
        auto* block = buffered && (history_inputs & (1u << channel))
            ? history.write(channel + first_channel) : nullptr;
        float peak = 0.f;

        for (jack_nframes_t frame = 0; frame < frame_count; ++frame) {
            const float sample = process_sample(input[frame], gain, false);
            if (block) block[frame] = sample;
            peak = std::max(peak, std::fabs(sample));
        }

        input_peaks[channel].store(peak, std::memory_order_relaxed);
    }

    auto read_input = [&](unsigned index, jack_nframes_t frame) {
        return process_sample(input_buffers[index][frame], input_gains[index], false);
    };
    auto process_internal = [&](unsigned slot, float input, jack_nframes_t frame) {
        const auto* plugin = audio_plugins[slot];
        if (!plugin || !plugin->process) return input;
        const float mix = rack_mix[slot] + mix_step[slot] * (frame + 1);
        internal_plugins::Values values{};
        for (unsigned i = 0; i < plugin->parameter_count; ++i)
            values[i] = rack_parameters[slot][i] + parameter_step[slot][i] * (frame + 1);
        return plugin->process(input, mix, values);
    };

    const auto wanted = sequence - vst3::latency_blocks;
    // The transport thread owns IPC. Process each slot once, in graph order.
    for (unsigned i = 0; i < rack_order.size && buffered; ++i) {
        const unsigned slot = rack_order.slots[i];
        const auto& effect = audio_rack.slots[slot];
        auto& stage = vst_slots[slot];
        auto* left = history.write(effect_rack::left_source(slot));
        auto* right = history.write(effect_rack::right_source(slot));
        const auto* plugin = audio_plugins[slot];
        if (plugin && plugin->process) {
            const auto input = history.mix(rack_delays, effect.sources, stage.input_delay, input_buffers, input_gains);
            for (jack_nframes_t frame = 0; frame < frame_count; ++frame) {
                left[frame] = process_sample(process_internal(slot, input.sample(frame), frame), 1.f, false);
                right[frame] = 0.f;
            }
            continue;
        }

        vst3::AudioBlock* request = nullptr;
        const vst3::AudioBlock* wet = nullptr;
        const bool uses_wet = rack_mix[slot] != 0.f || mix_target[slot] != 0.f;
        if (!uses_wet) {
            stage.first_sequence = sequence;
            stage.wet_paused = true;
        }
        const bool transport_active = stage.has_input && uses_wet;
        if (stage.bridge && stage.transport_active != transport_active) {
            stage.bridge->set_active(transport_active);
            stage.transport_active = transport_active;
        }
        if (stage.bridge && stage.bridge->available()) {
            while (const auto* response = stage.bridge->responses.readable()) {
                if (!uses_wet) {
                    stage.bridge->responses.release();
                    continue;
                }
                const auto delta = static_cast<int>(response->sequence - wanted);
                if (delta > 0) break;
                if (delta == 0 && response->request.frames == frame_count
                    && response->latency == stage.plugin_latency
                    && static_cast<int>(response->sequence - stage.first_sequence) >= 0) {
                    wet = response;
                    break;
                }
                stage.bridge->responses.release();
            }
            if (transport_active) request = stage.bridge->requests.writable();
        }
        if (stage.wet_paused) {
            if (wet) stage.wet_paused = false;
            // Start the wet fade only when the first fresh worker block arrives.
            else mix_target[slot] = 0.f;
        }
        const unsigned output_delay = rack_delays[effect_rack::left_source(slot) - 1];
        const auto right_sources = effect.right_input();
        const bool shared_input = right_sources == effect.sources;
        if (request) {
            const auto send_left = history.mix(rack_delays, effect.sources, stage.input_delay, input_buffers, input_gains);
            const auto send_right = shared_input ? RackHistory::Mix{}
                : history.mix(rack_delays, right_sources, stage.input_delay, input_buffers, input_gains);
            for (jack_nframes_t frame = 0; frame < frame_count; ++frame) {
                request->samples[frame] = send_left.sample(frame);
                request->right_samples[frame] = shared_input ? request->samples[frame] : send_right.sample(frame);
            }
        }
        if (wet && rack_mix[slot] == effect_rack::fully_wet && mix_target[slot] == effect_rack::fully_wet) {
            for (jack_nframes_t frame = 0; frame < frame_count; ++frame) {
                left[frame] = process_sample(wet->samples[frame], 1.f, false);
                right[frame] = process_sample(wet->right_samples[frame], 1.f, false);
            }
        } else {
            const auto dry_left_input = history.mix(rack_delays, effect.sources, output_delay, input_buffers, input_gains);
            const auto dry_right_input = shared_input ? RackHistory::Mix{}
                : history.mix(rack_delays, right_sources, output_delay, input_buffers, input_gains);
            for (jack_nframes_t frame = 0; frame < frame_count; ++frame) {
                const float dry_left = dry_left_input.sample(frame);
                const float dry_right = shared_input ? dry_left : dry_right_input.sample(frame);
                const float mix = rack_mix[slot] + mix_step[slot] * (frame + 1);
                // A missed worker deadline uses the same delayed dry block at unity.
                left[frame] = wet ? process_sample(dry_left * (1.f - mix)
                    + process_sample(wet->samples[frame], mix, false), 1.f, false) : dry_left;
                right[frame] = wet ? process_sample(dry_right * (1.f - mix)
                    + process_sample(wet->right_samples[frame], mix, false), 1.f, false) : dry_right;
            }
        }
        if (request) {
            request->sequence = sequence;
            request->request = {frame_count, effect.parameters};
            stage.bridge->requests.publish();
        }
        if (wet) stage.bridge->responses.release();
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
        const bool silent = !(input || plan.inputs) || stale_path
            || PatchFade<channel_count>::includes(patch_request, channel) || channel_is_silent(muted, solo, channel);
        const float target = silent ? 0.f
            : (route ? 1.f : input_gains[source - first_channel]) * volumes[channel].load(std::memory_order_relaxed);

        // A newly patched source must start its ramp at zero.
        const unsigned path = route ? effect_rack::disconnected + route : source;
        const bool source_changed = path != previous_sources[channel];
        float level = source_changed ? 0.f : levels[channel];
        const float step = frame_count ? (target - level) / frame_count : 0.f;
        float peak = 0.f;
        auto& equalizer = equalizers[channel];
        ThreeBandEqualizer::Gains band_gains{};
        for (unsigned band = 0; band < ThreeBandEqualizer::band_count; ++band)
            band_gains[band] = eq_gains[channel][band].load(std::memory_order_relaxed);
        equalizer.begin_block(band_gains, frame_count, source_changed);
        const auto rendered = buffered && plan.inputs ? history.tap(route, 0, input_buffers, input_gains)
            : RackHistory::Tap{};

        for (jack_nframes_t frame = 0; frame < frame_count; ++frame) {
            level += step;
            float sample = 0.f;
            if (plan.inputs) {
                sample = buffered ? rendered.sample(frame) : effect_rack::render(audio_rack, plan, route,
                    [&](unsigned index) { return read_input(index, frame); },
                    [&](unsigned slot, effect_rack::EffectSamples input) {
                        const auto* plugin = audio_plugins[slot];
                        if (plugin && plugin->process)
                            return effect_rack::EffectSamples{process_internal(slot, input[0], frame), 0.f};
                        return input;
                    });
                sample = equalizer.process(sample);
            } else if (input) {
                sample = equalizer.process(process_sample(input[frame], 1.f, false));
            }
            output[frame] = process_sample(sample, level, false);
            peak = std::max(peak, std::fabs(output[frame]));
        }

        equalizer.end_block();
        levels[channel] = target;
        previous_sources[channel] = path;
        output_peaks[channel].store(peak, std::memory_order_relaxed);
        // A hardware connection must wait until the mute ramp has completed.
        if (muted)
            settled_mute_generations[channel].store(mute_generation, std::memory_order_release);
    }

    rack_mix = mix_target;
    for (unsigned i = 0; i < effect_rack::count; ++i)
        rack_parameters[i] = audio_rack.slots[i].parameters;
    if (frame_count) patch_fade.complete_block(patch_request);
    if (rack_changed) consumed_rack_version.store(audio_rack_version, std::memory_order_release);
    return 0;
}
}
