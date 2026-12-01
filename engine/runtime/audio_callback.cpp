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
    std::array<const float*, channel_count> input_buffers{};
    std::array<float, channel_count> input_gains{};
    if (rack_exchange.read(next_rack, audio_rack_version)) {
        for (unsigned output = 0; output < channel_count; ++output) {
            auto& plan = rack_plans[output];
            plan = {};
            const auto route = next_rack.routes[output];
            if (route && route != effect_rack::disconnected)
                next_rack.resolve(route, plan);
        }
        for (const auto& slot : vst_slots)
            if (slot.bridge) slot.bridge->set_active(false);
        for (unsigned i = 0; i < effect_rack::count; ++i) {
            const auto& effect = next_rack.slots[i];
            audio_plugins[i] = internal_plugins::find(effect.kind);
            auto& stage = vst_slots[i];
            auto* next_bridge = effect.worker ? vst_workers[effect.worker - 1].bridge.get() : nullptr;
            const auto source = effect_rack::left_source(i);
            if (next_bridge && (next_bridge != stage.bridge || !next_rack.same_effect_path(audio_rack, source)))
                stage.first_sequence = vst_sequence;
            stage.bridge = next_bridge;
            stage.plan = {};
            if (stage.bridge) {
                next_rack.resolve(source, stage.plan);
                stage.bridge->set_active(stage.plan.inputs != 0);
            }
        }
        audio_rack = next_rack;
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
    auto process_effect = [&](unsigned slot, effect_rack::EffectSamples input, jack_nframes_t frame) -> effect_rack::EffectSamples {
        const auto* plugin = audio_plugins[slot];
        const float mix = rack_mix[slot] + mix_step[slot] * (frame + 1);
        if (!plugin || !plugin->process) {
            const auto* wet = vst_slots[slot].wet;
            const float dry_left = input[0] * (1.f - mix);
            const float dry_right = input[1] * (1.f - mix);
            if (!wet || mix == 0.f) return {dry_left, dry_right};
            return {dry_left + process_sample(wet->samples[frame], mix, false),
                dry_right + process_sample(wet->right_samples[frame], mix, false)};
        }
        internal_plugins::Values values{};
        for (unsigned i = 0; i < plugin->parameter_count; ++i)
            values[i] = rack_parameters[slot][i] + parameter_step[slot][i] * (frame + 1);
        return {plugin->process(input[0], mix, values), 0.f};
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
    if (frame_count && frame_count <= vst3::maximum_frames) {
        for (unsigned target = 0; target < effect_rack::count; ++target) {
            auto& stage = vst_slots[target];
            if (!stage.bridge || !stage.bridge->available() || !stage.plan.inputs) continue;
            if (auto* block = stage.bridge->requests.writable()) {
                const auto route = effect_rack::left_source(target);
                block->sequence = sequence;
                block->request = {frame_count, audio_rack.slots[target].parameters};
                for (jack_nframes_t frame = 0; frame < frame_count; ++frame) {
                    effect_rack::render(audio_rack, stage.plan, route,
                        [&](unsigned index) { return read_input(index, frame); },
                        [&](unsigned slot, effect_rack::EffectSamples input) {
                            if (slot != target) return process_effect(slot, input, frame);
                            block->samples[frame] = input[0];
                            block->right_samples[frame] = input[1];
                            return input;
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
        bool priming = false;
        for (unsigned i = 0; i < plan.size; ++i) {
            const auto& stage = vst_slots[plan.slots[i]];
            if (stage.bridge && stage.bridge->available() && mix_target[plan.slots[i]] != 0.f
                && static_cast<int>(wanted - stage.first_sequence) < 0) {
                priming = true;
                break;
            }
        }
        const bool silent = !(input || plan.inputs) || stale_path || priming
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

        for (jack_nframes_t frame = 0; frame < frame_count; ++frame) {
            level += step;
            float sample = 0.f;
            if (plan.inputs) {
                sample = effect_rack::render(audio_rack, plan, route,
                    [&](unsigned index) { return read_input(index, frame); },
                    [&](unsigned slot, effect_rack::EffectSamples input) {
                        return process_effect(slot, input, frame);
                    });
                sample = equalizer.process(sample);
            } else if (input) {
                sample = equalizer.process(process_sample(input[frame], 1.f, false));
            }
            output[frame] = process_sample(sample, level, false);
            peak = std::fmax(peak, std::fabs(output[frame]));
        }

        equalizer.end_block();
        levels[channel] = target;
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
    if (frame_count) patch_fade.complete_block(patch_request);
    return 0;
}
}
