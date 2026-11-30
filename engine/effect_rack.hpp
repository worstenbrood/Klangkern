#pragma once

#include "internal_plugins.hpp"
#include <array>
#include <atomic>
#include <istream>
#include <ostream>
#include <string>

namespace effect_rack {
constexpr unsigned count = 8;
constexpr unsigned disconnected = 2 * count + 1;
constexpr unsigned source_mask = (1u << (2 * count)) - 1;
constexpr unsigned source_bit(unsigned source) noexcept {
    return source > 0 && source < disconnected ? 1u << (source - 1) : 0;
}
constexpr unsigned empty = 0;

struct Slot {
    unsigned kind{}, sources{}, bypass{}, parameter_count{};
    internal_plugins::Values parameters{};
};

struct Plan {
    unsigned inputs{}, visited{};
    std::array<unsigned, count> slots{};
    unsigned size{};
};

struct Rack {
    std::array<Slot, count> slots{};
    std::array<unsigned, count> routes{};

    unsigned vst_slot() const noexcept {
        for (unsigned i = 0; i < count; ++i)
            if (internal_plugins::is_external(slots[i].kind)) return i;
        return count;
    }

    bool valid_source(unsigned source) const noexcept {
        return source <= count || (source < disconnected && slots[source - count - 1].kind != empty);
    }

    bool resolve(unsigned source, Plan& plan, unsigned ancestors = 0) const noexcept {
        if (!valid_source(source))
            return false;
        const unsigned bit = source_bit(source);
        if (source <= count) {
            plan.inputs |= bit;
            return true;
        }
        if (ancestors & bit)
            return false;
        if (plan.visited & bit)
            return true;
        const unsigned slot = source - count - 1;
        for (unsigned upstream = slots[slot].sources; upstream; upstream &= upstream - 1)
            if (!resolve(__builtin_ctz(upstream) + 1, plan, ancestors | bit))
                return false;
        plan.slots[plan.size++] = slot;
        plan.visited |= bit;
        return true;
    }

    bool read(std::istream& stream) {
        unsigned vst_instances = 0;
        for (auto& slot : slots) {
            if (!(stream >> slot.kind >> slot.sources >> slot.bypass >> slot.parameter_count)
                || slot.parameter_count > internal_plugins::max_parameters || slot.bypass > 1
                || slot.sources > source_mask || (slot.kind == empty && slot.sources != 0))
                return false;
            if (internal_plugins::is_external(slot.kind) && ++vst_instances > 1)
                return false;
            const auto* plugin = internal_plugins::find(slot.kind);
            if (plugin && slot.parameter_count != plugin->parameter_count)
                return false;
            for (unsigned i = 0; i < slot.parameter_count; ++i)
                if (!(stream >> slot.parameters[i]) || (plugin ? !plugin->parameters[i].accepts(slot.parameters[i])
                    : !std::isfinite(slot.parameters[i]) || slot.parameters[i] < 0.f || slot.parameters[i] > 1.f))
                    return false;
        }
        Plan plan;
        for (unsigned i = 0; i < count; ++i) {
            if (slots[i].kind != empty && !resolve(count + i + 1, plan))
                return false;
        }
        for (auto& route : routes)
            if (!(stream >> route) || (route != disconnected && !valid_source(route)))
                return false;
        std::string extra;
        return !(stream >> extra);
    }

    bool same_path(const Rack& other, unsigned output) const noexcept {
        if (routes[output] != other.routes[output])
            return false;
        if (routes[output] <= count || routes[output] == disconnected)
            return true;
        Plan plan;
        resolve(routes[output], plan);
        for (unsigned i = 0; i < plan.size; ++i) {
            const auto index = plan.slots[i];
            if (slots[index].kind != other.slots[index].kind || slots[index].sources != other.slots[index].sources)
                return false;
        }
        return true;
    }

    void write(std::ostream& json, unsigned revision) const {
        json << "{\"revision\":" << revision << ",\"slots\":[";
        for (unsigned i = 0; i < count; ++i) {
            const auto& slot = slots[i];
            if (i) json << ',';
            json << "{\"kind\":" << slot.kind << ",\"sources\":" << slot.sources
                 << ",\"bypass\":" << (slot.bypass ? "true" : "false")
                 << ",\"parameters\":[";
            for (unsigned parameter = 0; parameter < slot.parameter_count; ++parameter) {
                if (parameter) json << ',';
                json << slot.parameters[parameter];
            }
            json << "]}";
        }
        json << "],\"routes\":[";
        for (unsigned i = 0; i < count; ++i) {
            if (i) json << ',';
            json << routes[i];
        }
        json << "]}";
    }
};

template<class ReadInput, class ProcessEffect>
float render(const Rack& rack, const Plan& plan, unsigned route,
    ReadInput read_input, ProcessEffect process_effect) noexcept
{
    std::array<float, 2 * count> samples{};
    for (unsigned inputs = plan.inputs; inputs; inputs &= inputs - 1) {
        const unsigned input = __builtin_ctz(inputs);
        samples[input] = read_input(input);
    }
    for (unsigned i = 0; i < plan.size; ++i) {
        const unsigned slot = plan.slots[i];
        float sum = 0.f;
        for (unsigned upstream = rack.slots[slot].sources; upstream; upstream &= upstream - 1)
            sum += samples[__builtin_ctz(upstream)];
        const float sample = process_effect(slot, std::isfinite(sum) ? sum : 0.f);
        samples[count + slot] = std::isfinite(sample) ? sample : 0.f;
    }
    return samples[route - 1];
}

// The control thread publishes one snapshot. Audio keeps its previous block's
// snapshot if a write overlaps the read, without spinning or waiting.
class Exchange {
    struct AtomicSlot {
        std::atomic<unsigned> kind{}, sources{}, bypass{}, parameter_count{};
        std::array<std::atomic<float>, internal_plugins::max_parameters> parameters{};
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
                slots[i].bypass.load(), slots[i].parameter_count.load(), {}};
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
