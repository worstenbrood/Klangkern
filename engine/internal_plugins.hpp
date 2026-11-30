#pragma once

#include "effects.hpp"
#include "vst3/block_protocol.hpp"
#include <array>
#include <deque>
#include <iomanip>
#include <istream>
#include <ostream>
#include <sstream>
#include <string>

namespace internal_plugins {
constexpr unsigned max_parameters = vst3::maximum_parameters;
using Values = std::array<float, max_parameters>;
enum class Type { Float, Integer, Boolean };

struct Parameter {
    const char* id;
    const char* name;
    Type type;
    float min, max, initial, step;
    const char* unit;
    bool host_bypass{};

    bool accepts(float value) const noexcept {
        return std::isfinite(value) && value >= min && value <= max
            && (type == Type::Float || std::trunc(value) == value);
    }
};

struct AudioBus {
    const char* name;
    unsigned channels;
};

struct Plugin {
    const char* id;
    const char* name;
    unsigned parameter_count;
    std::array<Parameter, max_parameters> parameters;
    float (*process)(float, float, const Values&) noexcept;
    AudioBus input;
    AudioBus output;
};

inline constexpr AudioBus mono_input{"Input", 1};
inline constexpr AudioBus mono_output{"Output", 1};

// Indices are persisted as rack kinds. Append new definitions to preserve saved racks.
inline constexpr std::array plugins{
    Plugin{},
    Plugin{"saturation", "Saturation", 1,
        {{{"drive", "Drive", Type::Float, 0.f, max_saturation_drive, default_saturation_drive, .1f, ""}}},
        [](float sample, float mix, const Values& values) noexcept {
            return apply_saturation(sample, 1.f, mix, values[0]);
        }, mono_input, mono_output},
    Plugin{"trim", "Trim", 1, {{{"gain", "Gain", Type::Float, 0.f, 2.f, 1.f, .01f, "×"}}},
        [](float sample, float mix, const Values& values) noexcept {
            return sample * (1.f + mix * (values[0] - 1.f));
        }, mono_input, mono_output},
};

struct ExternalPlugin {
    unsigned kind{};
    std::string id, name;
    std::string input_name, output_name;
    std::array<std::string, max_parameters> parameter_ids, parameter_names, units;
    Plugin definition{};
};
inline std::deque<ExternalPlugin> external_plugins;

inline bool is_external(unsigned kind) noexcept { return kind >= plugins.size(); }

inline const Plugin* find(unsigned kind) noexcept
{
    if (!is_external(kind)) return &plugins[kind];
    for (const auto& plugin : external_plugins)
        if (plugin.kind == kind) return &plugin.definition;
    return nullptr;
}

inline void load_external(std::istream& catalog)
{
    std::string line;
    while (std::getline(catalog, line)) {
        std::istringstream input(line);
        auto& plugin = external_plugins.emplace_back();
        unsigned count;
        if (!(input >> plugin.kind >> std::quoted(plugin.id) >> std::quoted(plugin.name)
              >> std::quoted(plugin.input_name) >> plugin.definition.input.channels
              >> std::quoted(plugin.output_name) >> plugin.definition.output.channels >> count)
            || !is_external(plugin.kind) || count > max_parameters) {
            external_plugins.pop_back();
            continue;
        }
        bool valid = true;
        for (unsigned i = 0; i < count; ++i) {
            auto& param = plugin.definition.parameters[i];
            unsigned bypass;
            if (!(input >> std::quoted(plugin.parameter_ids[i]) >> std::quoted(plugin.parameter_names[i])
                  >> std::quoted(plugin.units[i]) >> param.initial >> param.step >> bypass)
                || !std::isfinite(param.initial) || param.initial < 0.f || param.initial > 1.f
                || !(param.step > 0.f && param.step <= 1.f) || bypass > 1) {
                valid = false;
                break;
            }
            param = {plugin.parameter_ids[i].c_str(), plugin.parameter_names[i].c_str(),
                bypass ? Type::Boolean : Type::Float, 0.f, 1.f, param.initial, param.step,
                plugin.units[i].c_str(), bypass != 0};
        }
        if (!valid) {
            external_plugins.pop_back();
            continue;
        }
        plugin.definition.id = plugin.id.c_str();
        plugin.definition.name = plugin.name.c_str();
        plugin.definition.parameter_count = count;
        plugin.definition.input.name = plugin.input_name.c_str();
        plugin.definition.output.name = plugin.output_name.c_str();
    }
}

inline void write_catalog(std::ostream& json)
{
    json << '[';
    auto write_bus = [&](const char* key, const AudioBus& bus) {
        json << ",\"" << key << "\":[{\"name\":" << std::quoted(bus.name)
             << ",\"channels\":" << bus.channels << "}]";
    };
    auto write_plugin = [&](unsigned kind, const Plugin& plugin) {
        if (kind > 1) json << ',';
        json << "{\"kind\":" << kind << ",\"id\":" << std::quoted(plugin.id)
             << ",\"name\":" << std::quoted(plugin.name)
             << ",\"format\":\"" << (is_external(kind) ? "vst3" : "internal") << '"';
        write_bus("inputs", plugin.input);
        write_bus("outputs", plugin.output);
        json << ",\"parameters\":[";
        for (unsigned i = 0; i < plugin.parameter_count; ++i) {
            if (i) json << ',';
            const auto& param = plugin.parameters[i];
            const char* type = param.type == Type::Float ? "float" : param.type == Type::Integer ? "integer" : "boolean";
            json << "{\"id\":" << std::quoted(param.id) << ",\"name\":" << std::quoted(param.name) << ",\"type\":\"" << type
                 << "\",\"min\":" << param.min << ",\"max\":" << param.max << ",\"default\":" << param.initial
                 << ",\"step\":" << param.step << ",\"unit\":" << std::quoted(param.unit) << '}';
        }
        json << "]}";
    };
    for (unsigned kind = 1; kind < plugins.size(); ++kind) write_plugin(kind, plugins[kind]);
    for (const auto& plugin : external_plugins) write_plugin(plugin.kind, plugin.definition);
    json << ']';
}
}
