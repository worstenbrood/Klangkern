#include "../runtime/engine.hpp"

#include <algorithm>
#include <cmath>

namespace klangkern {

google::protobuf::RepeatedPtrField<wire::Plugin>
Engine::effect_catalog(const std::deque<internal_plugins::ExternalPlugin>& external)
{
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
    for (const auto& plugin : external)
        add(plugin.kind, plugin.definition);
    return result;
}

namespace {
constexpr unsigned max_catalog_plugins = 24 + effect_rack::count;
constexpr std::size_t max_catalog_label_bytes = 512;
constexpr std::size_t class_id_length = 32;

bool valid_label(const std::string& value)
{
    return value.size() <= max_catalog_label_bytes && std::none_of(value.begin(), value.end(),
        [](unsigned char ch) { return ch <= 31 || ch == 127; });
}

bool read_plugin(const wire::Plugin& value, internal_plugins::ExternalPlugin& plugin)
{
    if (!internal_plugins::is_external(value.kind()) || value.format() != "vst3"
        || value.id().size() != class_id_length
        || !std::all_of(value.id().begin(), value.id().end(), [](char ch) {
            return (ch >= '0' && ch <= '9') || (ch >= 'A' && ch <= 'F');
        })
        || !valid_label(value.name()) || value.inputs_size() != 1 || value.outputs_size() != 1
        || value.parameters_size() > internal_plugins::max_parameters)
        return false;
    const auto& input = value.inputs(0);
    const auto& output = value.outputs(0);
    if (input.channels() < 1 || input.channels() > 2 || output.channels() < 1 || output.channels() > 2
        || !valid_label(input.name()) || !valid_label(output.name()))
        return false;
    plugin.kind = value.kind();
    plugin.id = value.id();
    plugin.name = value.name();
    plugin.input_name = input.name();
    plugin.output_name = output.name();
    auto& definition = plugin.definition;
    definition.id = plugin.id.c_str();
    definition.name = plugin.name.c_str();
    definition.input = {plugin.input_name.c_str(), input.channels()};
    definition.output = {plugin.output_name.c_str(), output.channels()};
    definition.parameter_count = value.parameters_size();
    for (unsigned index = 0; index < definition.parameter_count; ++index) {
        const auto& param = value.parameters(index);
        const bool bypass = param.host_bypass();
        if (!valid_label(param.id()) || !valid_label(param.name()) || !valid_label(param.unit())
            || param.type() != (bypass ? "boolean" : "float") || param.min() != 0.f || param.max() != 1.f
            || !std::isfinite(param.default_value()) || param.default_value() < 0.f || param.default_value() > 1.f
            || !(param.step() > 0.f && param.step() <= 1.f))
            return false;
        plugin.parameter_ids[index] = param.id();
        plugin.parameter_names[index] = param.name();
        plugin.units[index] = param.unit();
        definition.parameters[index] = {plugin.parameter_ids[index].c_str(), plugin.parameter_names[index].c_str(),
            bypass ? internal_plugins::Type::Boolean : internal_plugins::Type::Float,
            0.f, 1.f, param.default_value(), param.step(), plugin.units[index].c_str(), bypass};
    }
    return true;
}

const wire::Plugin* find_kind(const google::protobuf::RepeatedPtrField<wire::Plugin>& plugins, unsigned kind)
{
    const auto item = std::find_if(plugins.begin(), plugins.end(),
        [kind](const auto& plugin) { return plugin.kind() == kind; });
    return item == plugins.end() ? nullptr : &*item;
}
} // namespace

wire::Reply Engine::update_vst3_catalog(const wire::Vst3CatalogUpdate& message)
{
    wire::Reply reply;
    reply.set_error(wire::ERROR_INVALID_REQUEST);
    if (worker_socket.empty() || message.plugins_size() > max_catalog_plugins) return reply;
    try {
        std::deque<internal_plugins::ExternalPlugin> next;
        for (const auto& plugin : message.plugins()) {
            if (std::any_of(next.begin(), next.end(), [&](const auto& entry) { return entry.kind == plugin.kind(); })
                || !read_plugin(plugin, next.emplace_back()))
                return reply;
        }
        for (const auto& slot : rack.slots) {
            if (!internal_plugins::is_external(slot.kind)) continue;
            const auto* previous = find_kind(catalog_metadata, slot.kind);
            const auto* candidate = find_kind(message.plugins(), slot.kind);
            if (previous && (!candidate || previous->SerializeAsString() != candidate->SerializeAsString()))
                return reply;
        }
        auto metadata = effect_catalog(next);
        internal_plugins::external_plugins.swap(next);
        catalog_metadata.Swap(&metadata);
        reply.mutable_ack();
    } catch (const std::bad_alloc&) {
        reply.set_error(wire::ERROR_RACK_RESOURCES_UNAVAILABLE);
    }
    return reply;
}

} // namespace klangkern
