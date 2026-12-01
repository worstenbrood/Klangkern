#pragma once

#include "../dsp/internal_plugins.hpp"
#include <array>
#include <atomic>
#include <cstdint>
#include <istream>
#include <string>

namespace effect_rack {
constexpr unsigned count = 8;
// Keep persisted input, left output, and disconnected IDs stable.
constexpr unsigned disconnected = 2 * count + 1;
constexpr unsigned last_source = disconnected + count;
constexpr unsigned source_mask = ((1u << last_source) - 1) & ~(1u << (disconnected - 1));
constexpr unsigned mirrored_input = ~0u;
constexpr unsigned source_bit(unsigned source) noexcept {
    return source > 0 && source <= last_source && source != disconnected ? 1u << (source - 1) : 0;
}
constexpr unsigned left_source(unsigned slot) noexcept { return count + slot + 1; }
constexpr unsigned right_source(unsigned slot) noexcept { return disconnected + slot + 1; }
constexpr unsigned empty = 0;
constexpr unsigned hue_count = 360;
constexpr unsigned unset_hue = hue_count;
constexpr float fully_wet = 1.f;
using EffectSamples = std::array<float, 2>;

struct Slot {
    unsigned kind{}, sources{}, bypass{}, parameter_count{}, worker{};
    internal_plugins::Values parameters{};
    float wet{fully_wet};
    // Older racks fed the same mix to both inputs of a stereo plugin.
    unsigned right_sources{mirrored_input};
    // Control-plane metadata. The audio exchange does not copy it.
    unsigned color_hue{unset_hue};

    unsigned right_input() const noexcept { return right_sources == mirrored_input ? sources : right_sources; }
    unsigned input_sources() const noexcept { return sources | right_input(); }
};

struct Plan {
    unsigned inputs{}, visited{};
    std::array<unsigned, count> slots{};
    unsigned size{};
};

struct Rack {
    std::array<Slot, count> slots{};
    std::array<unsigned, count> routes{};

    void assign_missing_colors() noexcept {
        constexpr std::array<int, count> effect_hues{263, 53, 192, 328, 112, 19, 220, 157};
        constexpr int variation = 6;
        constexpr std::uint32_t seed_multiplier = 0x9e3779b1;
        for (unsigned i = 0; i < count; ++i) {
            auto& slot = slots[i];
            if (slot.kind == empty || slot.color_hue != unset_hue) continue;
            const std::uint32_t seed = (slot.kind ^ (i + 1)) * seed_multiplier;
            slot.color_hue = effect_hues[i] + static_cast<int>(seed % (2 * variation + 1)) - variation;
        }
    }

    bool valid_source(unsigned source) const noexcept {
        if (source <= count) return source != 0;
        if (!source_bit(source)) return false;
        if (source < disconnected) return slots[source - count - 1].kind != empty;
        const auto kind = slots[source - disconnected - 1].kind;
        if (!internal_plugins::is_external(kind)) return false;
        const auto* plugin = internal_plugins::find(kind);
        return !plugin || plugin->output.channels == 2;
    }

    bool resolve(unsigned source, Plan& plan, unsigned ancestors = 0) const noexcept {
        if (!valid_source(source))
            return false;
        if (source <= count) {
            plan.inputs |= source_bit(source);
            return true;
        }
        const unsigned slot = source - (source < disconnected ? count : disconnected) - 1;
        const unsigned bit = 1u << slot;
        if (ancestors & bit)
            return false;
        if (plan.visited & bit)
            return true;
        for (unsigned upstream = slots[slot].input_sources(); upstream; upstream &= upstream - 1)
            if (!resolve(__builtin_ctz(upstream) + 1, plan, ancestors | bit))
                return false;
        plan.slots[plan.size++] = slot;
        plan.visited |= bit;
        return true;
    }

    bool read(std::istream& stream) {
        for (auto& slot : slots) {
            if (!(stream >> slot.kind >> slot.sources >> slot.bypass >> slot.parameter_count)
                || slot.parameter_count > internal_plugins::max_parameters)
                return false;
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
                if (right >= 0) slot.right_sources = static_cast<unsigned>(right);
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
        assign_missing_colors();
        std::string extra;
        return !(stream >> extra) && valid();
    }

    bool valid() const noexcept {
        for (const auto& slot : slots) {
            if (slot.parameter_count > internal_plugins::max_parameters || slot.bypass > 1
                || (slot.color_hue != unset_hue && (slot.kind == empty || slot.color_hue >= hue_count))
                || !std::isfinite(slot.wet) || slot.wet < 0.f || slot.wet > fully_wet
                || (slot.sources & ~source_mask) || (slot.kind == empty && slot.sources != 0))
                return false;
            const auto* plugin = internal_plugins::find(slot.kind);
            if (slot.right_sources != mirrored_input
                && ((slot.right_sources & ~source_mask) || !internal_plugins::is_external(slot.kind)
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
        if (source <= count || source == disconnected)
            return true;
        return same_effect_path(other, source);
    }

    bool same_effect_path(const Rack& other, unsigned source) const noexcept {
        Plan plan;
        if (!resolve(source, plan)) return false;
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
    for (unsigned inputs = plan.inputs; inputs; inputs &= inputs - 1) {
        const unsigned input = __builtin_ctz(inputs);
        samples[input] = read_input(input);
    }
    for (unsigned i = 0; i < plan.size; ++i) {
        const unsigned slot = plan.slots[i];
        const auto mix = [&](unsigned upstream) {
            float sum = 0.f;
            for (; upstream; upstream &= upstream - 1) sum += samples[__builtin_ctz(upstream)];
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
        std::atomic<unsigned> kind{}, sources{}, bypass{}, parameter_count{}, worker{};
        std::array<std::atomic<float>, internal_plugins::max_parameters> parameters{};
        std::atomic<float> wet{fully_wet};
        std::atomic<unsigned> right_sources{mirrored_input};
    };
    std::array<AtomicSlot, count> slots{};
    std::array<std::atomic<unsigned>, count> routes{};
    std::atomic<unsigned> sequence{0};
public:
    unsigned publish(const Rack& rack) noexcept {
        ++sequence;
        for (unsigned i = 0; i < count; ++i) {
            slots[i].kind = rack.slots[i].kind;
            slots[i].sources = rack.slots[i].sources;
            slots[i].bypass = rack.slots[i].bypass;
            slots[i].parameter_count = rack.slots[i].parameter_count;
            slots[i].worker = rack.slots[i].worker;
            slots[i].wet = rack.slots[i].wet;
            slots[i].right_sources = rack.slots[i].right_sources;
            for (unsigned parameter = 0; parameter < internal_plugins::max_parameters; ++parameter)
                slots[i].parameters[parameter] = rack.slots[i].parameters[parameter];
            routes[i] = rack.routes[i];
        }
        return ++sequence;
    }

    bool read(Rack& rack, unsigned& version) const noexcept {
        const unsigned before = sequence.load();
        if (before == version || before % 2)
            return false;
        Rack snapshot;
        for (unsigned i = 0; i < count; ++i) {
            snapshot.slots[i] = {slots[i].kind.load(), slots[i].sources.load(),
                slots[i].bypass.load(), slots[i].parameter_count.load(), slots[i].worker.load(), {},
                slots[i].wet.load(), slots[i].right_sources.load()};
            for (unsigned parameter = 0; parameter < internal_plugins::max_parameters; ++parameter)
                snapshot.slots[i].parameters[parameter] = slots[i].parameters[parameter].load();
            snapshot.routes[i] = routes[i].load();
        }
        if (sequence.load() != before)
            return false;
        rack = snapshot;
        version = before;
        return true;
    }
};

}
