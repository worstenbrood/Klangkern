#pragma once

#include "effects.hpp"
#include <array>
#include <atomic>
#include <istream>
#include <ostream>
#include <string>

namespace effect_rack {
constexpr unsigned count = 8;
constexpr unsigned disconnected = 2 * count + 1;
enum Kind : unsigned { empty, saturation, trim };

struct Slot {
    unsigned kind{}, source{}, bypass{};
    float parameter{};
};

struct Chain {
    unsigned input{};
    std::array<unsigned, count> slots{};
    unsigned size{};
};

struct Rack {
    std::array<Slot, count> slots{};
    std::array<unsigned, count> routes{};

    bool valid_source(unsigned source) const noexcept {
        return source <= count || (source < disconnected && slots[source - count - 1].kind != empty);
    }

    bool resolve(unsigned source, Chain& chain) const noexcept {
        while (source > count) {
            if (!valid_source(source) || chain.size == count)
                return false;
            const unsigned slot = source - count - 1;
            chain.slots[chain.size++] = slot;
            source = slots[slot].source;
        }
        chain.input = source;
        return true;
    }

    bool read(std::istream& stream) {
        for (auto& slot : slots)
            if (!(stream >> slot.kind >> slot.source >> slot.bypass >> slot.parameter)
                || slot.kind > trim || slot.bypass > 1 || !std::isfinite(slot.parameter)
                || slot.parameter < 0.f || slot.parameter > max_saturation_drive
                || (slot.kind == empty && slot.source != 0))
                return false;
        for (const auto& slot : slots) {
            Chain chain;
            if (!resolve(slot.source, chain))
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
        unsigned source = routes[output];
        while (source > count && source < disconnected) {
            const auto& a = slots[source - count - 1];
            const auto& b = other.slots[source - count - 1];
            if (a.kind != b.kind || a.source != b.source)
                return false;
            source = a.source;
        }
        return true;
    }

    void write(std::ostream& json, unsigned revision) const {
        json << "{\"revision\":" << revision << ",\"slots\":[";
        for (unsigned i = 0; i < count; ++i) {
            const auto& slot = slots[i];
            if (i) json << ',';
            json << "{\"kind\":" << slot.kind << ",\"source\":" << slot.source
                 << ",\"bypass\":" << (slot.bypass ? "true" : "false")
                 << ",\"parameter\":" << slot.parameter << '}';
        }
        json << "],\"routes\":[";
        for (unsigned i = 0; i < count; ++i) {
            if (i) json << ',';
            json << routes[i];
        }
        json << "]}";
    }
};

// The control thread publishes one snapshot. Audio keeps its previous block's
// snapshot if a write overlaps the read, without spinning or waiting.
class Exchange {
    struct AtomicSlot {
        std::atomic<unsigned> kind{}, source{}, bypass{};
        std::atomic<float> parameter{};
    };
    std::array<AtomicSlot, count> slots{};
    std::array<std::atomic<unsigned>, count> routes{};
    std::atomic<unsigned> sequence{0};
public:
    unsigned publish(const Rack& rack) noexcept {
        ++sequence;
        for (unsigned i = 0; i < count; ++i) {
            slots[i].kind = rack.slots[i].kind;
            slots[i].source = rack.slots[i].source;
            slots[i].bypass = rack.slots[i].bypass;
            slots[i].parameter = rack.slots[i].parameter;
            routes[i] = rack.routes[i];
        }
        return ++sequence;
    }

    void read(Rack& rack, unsigned& version) const noexcept {
        const unsigned before = sequence.load();
        if (before == version || before % 2)
            return;
        Rack snapshot;
        for (unsigned i = 0; i < count; ++i) {
            snapshot.slots[i] = {slots[i].kind.load(), slots[i].source.load(),
                slots[i].bypass.load(), slots[i].parameter.load()};
            snapshot.routes[i] = routes[i].load();
        }
        if (sequence.load() == before) {
            rack = snapshot;
            version = before;
        }
    }
};

inline float apply(unsigned kind, float sample, float mix, float parameter) noexcept {
    if (kind == trim)
        return sample * (1.f + mix * (parameter / 5.f - 1.f));
    return apply_saturation(sample, 1.f, mix, parameter);
}
}
