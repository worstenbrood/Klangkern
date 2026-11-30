#pragma once

#include "effects.hpp"
#include <array>
#include <ostream>

namespace internal_plugins {
constexpr unsigned max_parameters = 4;
using Values = std::array<float, max_parameters>;
enum class Type { Float, Integer, Boolean };

struct Parameter {
    const char* id;
    const char* name;
    Type type;
    float min, max, initial, step;
    const char* unit;

    bool accepts(float value) const noexcept {
        return std::isfinite(value) && value >= min && value <= max
            && (type == Type::Float || std::trunc(value) == value);
    }
};

struct Plugin {
    const char* id;
    const char* name;
    unsigned parameter_count;
    std::array<Parameter, max_parameters> parameters;
    float (*process)(float, float, const Values&) noexcept;
};

// Indices are persisted as rack kinds. Append new definitions to preserve saved racks.
inline constexpr std::array plugins{
    Plugin{},
    Plugin{"saturation", "Saturation", 1,
        {{{"drive", "Drive", Type::Float, 0.f, max_saturation_drive, default_saturation_drive, .1f, ""}}},
        [](float sample, float mix, const Values& values) noexcept {
            return apply_saturation(sample, 1.f, mix, values[0]);
        }},
    Plugin{"trim", "Trim", 1, {{{"gain", "Gain", Type::Float, 0.f, 2.f, 1.f, .01f, "×"}}},
        [](float sample, float mix, const Values& values) noexcept {
            return sample * (1.f + mix * (values[0] - 1.f));
        }},
};

inline void write_catalog(std::ostream& json)
{
    json << '[';
    for (unsigned kind = 1; kind < plugins.size(); ++kind) {
        if (kind > 1) json << ',';
        const auto& plugin = plugins[kind];
        json << "{\"kind\":" << kind << ",\"id\":\"" << plugin.id << "\",\"name\":\"" << plugin.name
             << "\",\"format\":\"internal\",\"parameters\":[";
        for (unsigned i = 0; i < plugin.parameter_count; ++i) {
            if (i) json << ',';
            const auto& param = plugin.parameters[i];
            const char* type = param.type == Type::Float ? "float" : param.type == Type::Integer ? "integer" : "boolean";
            json << "{\"id\":\"" << param.id << "\",\"name\":\"" << param.name << "\",\"type\":\"" << type
                 << "\",\"min\":" << param.min << ",\"max\":" << param.max << ",\"default\":" << param.initial
                 << ",\"step\":" << param.step << ",\"unit\":\"" << param.unit << "\"}";
        }
        json << "]}";
    }
    json << ']';
}
}
