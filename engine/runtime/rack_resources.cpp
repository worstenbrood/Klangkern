#include "engine.hpp"

#include <arpa/inet.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>
#include <algorithm>
#include <cstring>

namespace klangkern {
namespace {
std::shared_ptr<vst3::RackBridge> connect_worker(const std::string& path, unsigned kind)
{
    sockaddr_un address{};
    if (path.size() >= sizeof(address.sun_path)) return {};
    address.sun_family = AF_UNIX;
    std::memcpy(address.sun_path, path.c_str(), path.size() + 1);
    const int fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
    if (fd < 0) return {};
    const auto request = htonl(kind);
    if (connect(fd, reinterpret_cast<sockaddr*>(&address), sizeof(address)) == 0
        && send(fd, &request, sizeof(request), MSG_NOSIGNAL) == sizeof(request)) {
        const int reader = dup(fd);
        if (reader >= 0) {
            try { return std::make_shared<vst3::RackBridge>(fd, reader); }
            catch (...) { close(reader); }
        }
    }
    close(fd);
    return {};
}
}

bool Engine::assign_workers(effect_rack::Rack& next, RackResources& resources, bool require_ready)
{
    std::array<bool, effect_rack::count> reused{};
    for (unsigned slot = 0; slot < effect_rack::count; ++slot) {
        if (next.slots[slot].kind == rack.slots[slot].kind) {
            next.slots[slot].worker = rack.slots[slot].worker;
            resources.bridges[slot] = rack_resources->bridges[slot];
            reused[slot] = bool(resources.bridges[slot]);
        }
    }
    for (unsigned slot = 0; slot < effect_rack::count; ++slot) {
        auto& effect = next.slots[slot];
        auto& bridge = resources.bridges[slot];
        if (!internal_plugins::is_external(effect.kind) || bridge) continue;
        if (!worker_socket.empty() && internal_plugins::find(effect.kind)) {
            unsigned instances = 0;
            for (const auto& candidate : next.slots) instances += candidate.kind == effect.kind;
            if (instances > engine_config::vst3_instances_per_class && require_ready) return false;
            for (unsigned prior = 0; prior < effect_rack::count; ++prior) {
                if (reused[prior] || rack.slots[prior].kind != effect.kind || !rack_resources->bridges[prior])
                    continue;
                bridge = rack_resources->bridges[prior];
                effect.worker = rack.slots[prior].worker;
                reused[prior] = true;
                break;
            }
            if (!bridge) {
                bridge = connect_worker(worker_socket, effect.kind);
                if (bridge) effect.worker = ++worker_serial;
            }
        } else {
            for (unsigned index = 0; index < vst_workers.size(); ++index) {
                const auto& worker = vst_workers[index];
                if (worker.kind != effect.kind || (require_ready && !worker.bridge->available())
                    || std::find(resources.bridges.begin(), resources.bridges.end(), worker.bridge) != resources.bridges.end())
                    continue;
                bridge = worker.bridge;
                effect.worker = index + 1;
                break;
            }
        }
        if (require_ready && !bridge && effect.kind != rack.slots[slot].kind) return false;
    }
    return true;
}

void Engine::size_history(const effect_rack::Rack& layout, RackResources& next)
{
    next.order = {};
    for (unsigned output = 0; output < layout.routes.size(); ++output) {
        const auto route = layout.routes[output];
        auto& plan = next.plans[output];
        plan = {};
        if (route && route != effect_rack::disconnected) {
            layout.resolve(route, plan);
            layout.resolve(route, next.order);
        }
    }
    for (unsigned slot = 0; slot < effect_rack::count; ++slot) {
        auto& dsp = next.plugins[slot];
        dsp = {};
        if (const auto* plugin = internal_plugins::find(layout.slots[slot].kind)) {
            dsp.parameter_count = plugin->parameter_count;
            dsp.process = plugin->process;
            for (unsigned index = 0; index < plugin->parameter_count; ++index) {
                const auto bit = std::uint32_t{1} << index;
                if (plugin->parameters[index].type == internal_plugins::Type::Float) dsp.float_parameters |= bit;
                if (plugin->parameters[index].host_bypass) dsp.bypass_parameters |= bit;
            }
        }
    }
    const auto& plan = next.order;
    RackHistory::Delays delays{}, required{};
    next.frames = std::min(current_frame_count.load(), vst3::maximum_frames);
    for (unsigned index = 0; index < plan.size; ++index) {
        const auto slot = plan.slots[index];
        auto sources = layout.slots[slot].input_sources();
        const auto input_delay = RackHistory::input_delay(delays, sources);
        const auto output_delay = input_delay + (next.bridges[slot]
            ? next.frames * vst3::latency_blocks + next.plugin_latencies[slot] : 0);
        const auto left = effect_rack::left_source(slot) - 1;
        const auto right = effect_rack::right_source(slot) - 1;
        delays[left] = delays[right] = output_delay;
        required[left] = std::max(required[left], vst3::maximum_frames);
        required[right] = std::max(required[right], vst3::maximum_frames);
        while (const auto source = sources.take_first()) {
            const auto age = output_delay - delays[source - 1];
            if (!age) continue;
            const auto frames = std::max(1u, next.frames);
            const auto samples = ((age + frames - 1) / frames + 1) * frames;
            required[source - 1] = std::max({required[source - 1], samples, vst3::maximum_frames});
        }
    }
    for (unsigned index = 0; index < required.size(); ++index) {
        const auto& current = rack_resources->history[index];
        if (!required[index]) next.history[index].reset();
        else if (current && current->capacity == required[index]) next.history[index] = current;
        else next.history[index] = std::make_shared<RackHistory::Ring>(required[index]);
    }
}

unsigned Engine::publish_rack(std::unique_ptr<RackResources> next)
{
    // Reserve ownership before publishing a borrowed pointer to the callback.
    retired_racks.emplace_back(0, nullptr);
    auto& retired = retired_racks.back();
    retired.second = std::move(rack_resources);
    rack_resources = std::move(next);
    retired.first = rack_exchange.publish(rack, rack_resources.get());
    return retired.first;
}

void Engine::maintain_rack()
{
    const auto consumed = consumed_rack_version.load(std::memory_order_acquire);
    retired_racks.erase(std::remove_if(retired_racks.begin(), retired_racks.end(),
        [consumed](const auto& entry) { return static_cast<int>(consumed - entry.first) >= 0; }),
        retired_racks.end());
    auto latencies = rack_resources->plugin_latencies;
    for (unsigned slot = 0; slot < effect_rack::count; ++slot) {
        const auto& bridge = rack_resources->bridges[slot];
        latencies[slot] = bridge ? bridge->plugin_latency() : 0;
    }
    if (latencies == rack_resources->plugin_latencies &&
        std::min(current_frame_count.load(), vst3::maximum_frames) == rack_resources->frames) return;
    try {
        auto next = std::make_unique<RackResources>(*rack_resources);
        next->plugin_latencies = latencies;
        size_history(rack, *next);
        publish_rack(std::move(next));
    } catch (const std::bad_alloc&) {
        // Keep the last working alignment if a larger history cannot be allocated.
    }
}
}
