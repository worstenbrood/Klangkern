#pragma once

#include "../dsp/internal_plugins.hpp"
#include "rack_sources.hpp"
#include <array>
#include <atomic>
#include <cstdint>
#include <istream>
#include <string>

namespace klangkern { struct RackResources; }
namespace effect_rack {
constexpr Sources mirrored_input{~std::uint64_t{0}};
constexpr unsigned empty = 0;
constexpr unsigned hue_count = 360;
constexpr unsigned unset_hue = hue_count;
constexpr float fully_wet = 1.f;
using EffectSamples = std::array<float, 2>;

struct Slot {
    unsigned kind{};
    Sources sources{};
    unsigned bypass{}, parameter_count{}, worker{};
    internal_plugins::Values parameters{};
    float wet{fully_wet};
    // Older racks fed the same mix to both inputs of a stereo plugin.
    Sources right_sources{mirrored_input};
    // Control-plane metadata. The audio exchange does not copy it.
    unsigned color_hue{unset_hue};

    Sources right_input() const noexcept { return right_sources == mirrored_input ? sources : right_sources; }
    Sources input_sources() const noexcept { return sources | right_input(); }
};

struct Plan {
    Sources inputs{};
    SlotMask visited{};
    std::array<unsigned, count> slots{};
    unsigned size{};
};

struct Rack {
    std::array<Slot, count> slots{};
    std::array<unsigned, channel_count> routes{};

    void assign_missing_colors() noexcept {
        constexpr std::array effect_hues{263, 53, 192, 328, 112, 19, 220, 157, 288, 78, 238};
        constexpr int variation = 6;
        constexpr std::uint32_t seed_multiplier = 0x9e3779b1;
        for (unsigned i = 0; i < count; ++i) {
            auto& slot = slots[i];
            if (slot.kind == empty || slot.color_hue != unset_hue) continue;
            const std::uint32_t seed = (slot.kind ^ (i + 1)) * seed_multiplier;
            slot.color_hue = effect_hues[i % effect_hues.size()]
                + static_cast<int>(seed % (2 * variation + 1)) - variation;
        }
    }

    bool valid_source(unsigned source, bool check_buses = true) const noexcept {
        if (source <= channel_count) return source != 0;
        if (!is_source(source)) return false;
        const auto slot = source_slot(source);
        const auto kind = slots[slot].kind;
        if (source == left_source(slot)) return kind != empty;
        if (!internal_plugins::is_external(kind)) return false;
        if (!check_buses) return true;
        const auto* plugin = internal_plugins::find(kind);
        return !plugin || plugin->output.channels == 2;
    }

    bool resolve(unsigned source, Plan& plan, SlotMask ancestors = 0, bool check_buses = true) const noexcept {
        if (!valid_source(source, check_buses))
            return false;
        if (source <= channel_count) {
            plan.inputs.add(source);
            return true;
        }
        const unsigned slot = source_slot(source);
        const auto bit = slot_bit(slot);
        if (ancestors & bit)
            return false;
        if (plan.visited & bit)
            return true;
        auto upstream = slots[slot].input_sources();
        while (const auto next = upstream.take_first())
            if (!resolve(next, plan, ancestors | bit, check_buses))
                return false;
        plan.slots[plan.size++] = slot;
        plan.visited |= bit;
        return true;
    }

    bool read(std::istream& stream) {
        for (auto& slot : slots) {
            unsigned sources;
            if (!(stream >> slot.kind >> sources >> slot.bypass >> slot.parameter_count)
                || (sources & ~legacy_source_mask)
                || slot.parameter_count > internal_plugins::max_parameters)
                return false;
            slot.sources = sources;
            for (unsigned i = 0; i < slot.parameter_count; ++i)
                if (!(stream >> slot.parameters[i])) return false;
        }
        for (auto& route : routes)
            if (!(stream >> route)) return false;
        // Older launcher snapshots end immediately after the routes.
        stream >> std::ws;
        if (!stream.eof())
            for (auto& slot : slots)
                if (!(stream >> slot.wet)) return false;
        stream >> std::ws;
        if (!stream.eof()) {
            for (auto& slot : slots) {
                int right;
                if (!(stream >> right) || right < -1) return false;
                if (right >= 0) {
                    if (static_cast<unsigned>(right) & ~legacy_source_mask) return false;
                    slot.right_sources = static_cast<unsigned>(right);
                }
            }
        }
        stream >> std::ws;
        if (!stream.eof()) {
            for (auto& slot : slots) {
                int hue;
                if (!(stream >> hue) || hue < -1 || hue >= static_cast<int>(hue_count)) return false;
                if (hue >= 0) slot.color_hue = static_cast<unsigned>(hue);
            }
        }
        stream >> std::ws;
        if (!stream.eof()) {
            for (auto& slot : slots) {
                for (auto* sources : {&slot.sources, &slot.right_sources}) {
                    unsigned length;
                    if (!(stream >> length) || length > last_source - legacy_mask_width) return false;
                    if (length && *sources == mirrored_input) return false;
                    for (unsigned i = 0; i < length; ++i) {
                        unsigned source;
                        if (!(stream >> source) || source <= legacy_mask_width || !is_source(source)) return false;
                        sources->add(source);
                    }
                }
            }
        }
        assign_missing_colors();
        std::string extra;
        return !(stream >> extra) && valid();
    }

    bool valid() const noexcept {
        for (const auto& slot : slots) {
            if (slot.parameter_count > internal_plugins::max_parameters || slot.bypass > 1
                || (slot.color_hue != unset_hue && (slot.kind == empty || slot.color_hue >= hue_count))
                || !std::isfinite(slot.wet) || slot.wet < 0.f || slot.wet > fully_wet
                || (slot.kind == empty && slot.sources))
                return false;
            const auto* plugin = internal_plugins::find(slot.kind);
            if (slot.right_sources != mirrored_input
                && (!internal_plugins::is_external(slot.kind)
                    || (plugin && plugin->input.channels != 2)))
                return false;
            if (plugin && slot.parameter_count != plugin->parameter_count)
                return false;
            for (unsigned i = 0; i < slot.parameter_count; ++i)
                if (plugin ? !plugin->parameters[i].accepts(slot.parameters[i])
                    : !std::isfinite(slot.parameters[i]) || slot.parameters[i] < 0.f || slot.parameters[i] > 1.f)
                    return false;
        }
        Plan plan;
        for (unsigned i = 0; i < count; ++i) {
            if (slots[i].kind != empty && !resolve(left_source(i), plan))
                return false;
        }
        for (auto route : routes)
            if (route && route != disconnected && !valid_source(route))
                return false;
        return true;
    }

    bool same_path(const Rack& other, unsigned output) const noexcept {
        if (routes[output] != other.routes[output])
            return false;
        const auto source = routes[output];
        if (source <= channel_count || source == disconnected)
            return true;
        return same_effect_path(other, source);
    }

    bool same_effect_path(const Rack& other, unsigned source, bool check_buses = true) const noexcept {
        Plan plan;
        if (!resolve(source, plan, 0, check_buses)) return false;
        for (unsigned i = 0; i < plan.size; ++i) {
            const auto index = plan.slots[i];
            if (slots[index].kind != other.slots[index].kind || slots[index].sources != other.slots[index].sources
                || slots[index].right_input() != other.slots[index].right_input()
                || slots[index].worker != other.slots[index].worker)
                return false;
        }
        return true;
    }


};

template<class ReadInput, class ProcessEffect>
float render(const Rack& rack, const Plan& plan, unsigned route,
    ReadInput read_input, ProcessEffect process_effect) noexcept
{
    std::array<float, last_source> samples{};
    auto inputs = plan.inputs;
    while (const auto source = inputs.take_first()) {
        samples[source - 1] = read_input(source - 1);
    }
    for (unsigned i = 0; i < plan.size; ++i) {
        const unsigned slot = plan.slots[i];
        const auto mix = [&](Sources upstream) {
            float sum = 0.f;
            while (const auto source = upstream.take_first()) sum += samples[source - 1];
            return std::isfinite(sum) ? sum : 0.f;
        };
        const auto& effect = rack.slots[slot];
        const float input_left = mix(effect.sources);
        const float input_right = effect.right_input() == effect.sources ? input_left : mix(effect.right_input());
        const auto [left, right] = process_effect(slot, EffectSamples{input_left, input_right});
        samples[left_source(slot) - 1] = std::isfinite(left) ? left : 0.f;
        samples[right_source(slot) - 1] = std::isfinite(right) ? right : 0.f;
    }
    return samples[route - 1];
}

// The control thread publishes one snapshot. Audio keeps its previous block's
// snapshot if a write overlaps the read, without spinning or waiting.
class Exchange {
    struct AtomicSlot {
        std::atomic<unsigned> kind{}, bypass{}, parameter_count{}, worker{};
        std::array<std::atomic<float>, internal_plugins::max_parameters> parameters{};
        std::atomic<float> wet{fully_wet};
        static_assert(std::atomic<std::uint64_t>::is_always_lock_free);
        std::array<std::atomic<std::uint64_t>, Sources::word_count> sources{}, right_sources{};
    };
    std::array<AtomicSlot, count> slots{};
    std::array<std::atomic<unsigned>, channel_count> routes{};
    std::atomic<unsigned> sequence{0};
    using Resources = const klangkern::RackResources*;
    static_assert(std::atomic<Resources>::is_always_lock_free);
    std::atomic<Resources> resources{};
public:
    unsigned publish(const Rack& rack, Resources runtime = nullptr) noexcept {
        ++sequence;
        for (unsigned i = 0; i < count; ++i) {
            slots[i].kind = rack.slots[i].kind;
            slots[i].bypass = rack.slots[i].bypass;
            slots[i].parameter_count = rack.slots[i].parameter_count;
            slots[i].worker = rack.slots[i].worker;
            slots[i].wet = rack.slots[i].wet;
            for (unsigned word = 0; word < Sources::word_count; ++word) {
                slots[i].sources[word] = rack.slots[i].sources.words[word];
                slots[i].right_sources[word] = rack.slots[i].right_sources.words[word];
            }
            for (unsigned parameter = 0; parameter < internal_plugins::max_parameters; ++parameter)
                slots[i].parameters[parameter] = rack.slots[i].parameters[parameter];
        }
        for (unsigned i = 0; i < channel_count; ++i) routes[i] = rack.routes[i];
        resources = runtime;
        return ++sequence;
    }

    bool read(Rack& rack, unsigned& version, Resources* runtime = nullptr) const noexcept {
        const unsigned before = sequence.load();
        if (before == version || before % 2)
            return false;
        Rack snapshot;
        for (unsigned i = 0; i < count; ++i) {
            snapshot.slots[i] = {slots[i].kind.load(), {},
                slots[i].bypass.load(), slots[i].parameter_count.load(), slots[i].worker.load(), {},
                slots[i].wet.load(), {}};
            for (unsigned word = 0; word < Sources::word_count; ++word) {
                snapshot.slots[i].sources.words[word] = slots[i].sources[word].load();
                snapshot.slots[i].right_sources.words[word] = slots[i].right_sources[word].load();
            }
            for (unsigned parameter = 0; parameter < internal_plugins::max_parameters; ++parameter)
                snapshot.slots[i].parameters[parameter] = slots[i].parameters[parameter].load();
        }
        for (unsigned i = 0; i < channel_count; ++i) snapshot.routes[i] = routes[i].load();
        const auto snapshot_resources = resources.load();
        if (sequence.load() != before)
            return false;
        rack = snapshot;
        if (runtime) *runtime = snapshot_resources;
        version = before;
        return true;
    }
};

}
