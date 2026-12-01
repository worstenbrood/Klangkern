#include "engine.hpp"
#include "../ipc/control_socket.hpp"
#include <algorithm>
#include <cstdio>
#include <cstdlib>
#include <sstream>
#include <unistd.h>

namespace klangkern {
using namespace engine_config;

bool Engine::register_ports(jack_client_t* client)
{
    for (unsigned channel = 0; channel < channel_count; ++channel) {
        gains[channel] = unity_gain;
        volumes[channel] = unity_volume;
        mutes[channel] = true;
        sources[channel] = channel + first_channel;
        saturation_drive[channel] = default_saturation_drive;
        applied_drive[channel] = default_saturation_drive;
        for (auto& gain : eq_gains[channel])
            gain = unity_gain;
        equalizers[channel].configure(static_cast<float>(jack_get_sample_rate(client)));

        const auto suffix = std::to_string(channel + first_channel);
        inputs[channel] = jack_port_register(client, (input_port_prefix + suffix).c_str(), JACK_DEFAULT_AUDIO_TYPE, JackPortIsInput, 0);
        outputs[channel] = jack_port_register(client, (output_port_prefix + suffix).c_str(), JACK_DEFAULT_AUDIO_TYPE, JackPortIsOutput, 0);
        if (!inputs[channel] || !outputs[channel])
            return false;
    }

    return true;
}

namespace {
template <typename Value, typename Apply>
void restore_patch(const char* variable, Apply apply)
{
    const auto* patch = std::getenv(variable);
    if (!patch)
        return;

    std::istringstream routes(patch);
    std::string line;
    while (std::getline(routes, line)) {
        std::istringstream route(line);
        unsigned output;
        Value value;
        std::string extra;
        if (!(route >> output >> value) || (route >> extra)
            || output < first_channel || output > channel_count)
            continue;
        apply(output - first_channel, value);
    }
}
} // namespace

void Engine::restore_mixer()
{
    restore_patch<unsigned>(mixer_patch_env, [this](unsigned channel, unsigned source) {
        if (source <= channel_count)
            sources[channel].store(source, std::memory_order_relaxed);
    });
    restore_patch<unsigned>(effects_patch_env, [this](unsigned channel, unsigned enabled) {
        if (enabled <= legacy_effect_saturation) {
            saturation[channel].store(enabled == legacy_effect_saturation, std::memory_order_relaxed);
            saturation_mix[channel] = static_cast<float>(enabled);
        }
    });
    restore_patch<float>(effect_drive_env, [this](unsigned channel, float drive) {
        if (drive >= minimum_saturation_drive && drive <= max_saturation_drive) {
            saturation_drive[channel].store(drive, std::memory_order_relaxed);
            applied_drive[channel] = drive;
        }
    });
}

void Engine::load_workers()
{
    if (const auto* catalog = std::getenv(vst3_catalog_env)) {
        std::istringstream input(catalog);
        internal_plugins::load_external(input);
    }
    if (const auto* workers = std::getenv(vst3_workers_env)) {
        std::istringstream input(workers);
        unsigned kind;
        int to_worker, from_worker;
        while (input >> kind >> to_worker >> from_worker) {
            if (!internal_plugins::is_external(kind) || !internal_plugins::find(kind)
                || to_worker <= STDERR_FILENO || from_worker <= STDERR_FILENO || to_worker == from_worker)
                continue;
            try {
                vst_workers.push_back({kind, std::make_unique<vst3::RackBridge>(to_worker, from_worker)});
            } catch (const std::exception& error) {
                std::fprintf(stderr, "VST3 worker disabled: %s\n", error.what());
                close(to_worker);
                close(from_worker);
            }
        }
    }
    if (const auto* saved_rack = std::getenv(effect_rack_env)) {
        std::istringstream settings(saved_rack);
        effect_rack::Rack restored;
        if (restored.read(settings)) {
            assign_workers(restored, rack, false);
            rack = restored;
            rack_exchange.publish(rack);
        }
    }
}

bool Engine::assign_workers(effect_rack::Rack& next, const effect_rack::Rack& current, bool require_ready) noexcept
{
    for (unsigned slot = 0; slot < effect_rack::count; ++slot) {
        if (next.slots[slot].kind == current.slots[slot].kind)
            next.slots[slot].worker = current.slots[slot].worker;
    }
    for (unsigned slot = 0; slot < effect_rack::count; ++slot) {
        auto& effect = next.slots[slot];
        if (!internal_plugins::is_external(effect.kind) || effect.worker
            || (require_ready && effect.kind == current.slots[slot].kind))
            continue;
        for (unsigned i = 0; i < vst_workers.size(); ++i) {
            const auto& worker = vst_workers[i];
            if (worker.kind != effect.kind || (require_ready && !worker.bridge->available()))
                continue;
            if (std::none_of(next.slots.begin(), next.slots.end(),
                    [i](const auto& other) { return other.worker == i + 1; })) {
                effect.worker = i + 1;
                break;
            }
        }
        if (require_ready && !effect.worker) return false;
    }
    return true;
}

int Engine::run(const char* socket_path)
{
    std::unique_ptr<jack_client_t, decltype(&jack_client_close)> connection{
        jack_client_open(jack_client_name, JackNoStartServer, nullptr), jack_client_close};
    auto* client = connection.get();
    if (!client) {
        std::fprintf(stderr, "JACK unavailable\n");
        return 1;
    }
    if (!register_ports(client)) return 1;

    jack_set_process_callback(client, [](jack_nframes_t frames, void* context) {
        return static_cast<Engine*>(context)->process(frames);
    }, this);
    jack_set_xrun_callback(client, [](void* context) {
        ++static_cast<Engine*>(context)->xruns;
        return 0;
    }, this);
    jack_on_shutdown(client, [](void* context) {
        static_cast<Engine*>(context)->running_ = 0;
    }, this);

    restore_mixer();
    load_workers();
    if (jack_activate(client) != 0) return 1;
    restore_hardware_ports(client);

    const int result = run_control_socket(socket_path, running_,
        [this, client](const wire::Request& request) { return handle_command(request, client); });
    connection.reset();
    vst_workers.clear();
    return result;
}
}
