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
template <typename Apply>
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
        unsigned value;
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
    restore_patch(mixer_patch_env, [this](unsigned channel, unsigned source) {
        if (source <= channel_count)
            sources[channel].store(source, std::memory_order_relaxed);
    });
}

void Engine::load_workers()
{
    if (const auto* path = std::getenv(vst3_worker_socket_env)) worker_socket = path;
    if (const auto* catalog = std::getenv(vst3_catalog_env)) {
        std::istringstream input(catalog);
        internal_plugins::load_external(input);
    }
    catalog_metadata = effect_catalog(internal_plugins::external_plugins);
    if (const auto* workers = worker_socket.empty() ? std::getenv(vst3_workers_env) : nullptr) {
        std::istringstream input(workers);
        unsigned kind;
        int to_worker, from_worker;
        while (input >> kind >> to_worker >> from_worker) {
            if (!internal_plugins::is_external(kind) || !internal_plugins::find(kind)
                || to_worker <= STDERR_FILENO || from_worker <= STDERR_FILENO || to_worker == from_worker)
                continue;
            try {
                vst_workers.push_back({kind, std::make_shared<vst3::RackBridge>(to_worker, from_worker)});
            } catch (const std::exception& error) {
                std::fprintf(stderr, "VST3 worker disabled: %s\n", error.what());
                close(to_worker);
                close(from_worker);
            }
        }
    }
    rack_resources = std::make_unique<RackResources>();
    auto resources = std::make_unique<RackResources>();
    if (const auto* saved_rack = std::getenv(effect_rack_env)) {
        std::istringstream settings(saved_rack);
        effect_rack::Rack restored;
        if (restored.read(settings)) {
            assign_workers(restored, *resources, false);
            rack = restored;
        }
    }
    size_history(rack, *resources);
    rack_resources = std::move(resources);
    audio_resources = rack_resources.get();
    update_worker_assignments();
    rack_exchange.publish(rack, rack_resources.get());
}

void Engine::update_worker_assignments() noexcept
{
    if (!worker_socket.empty()) {
        for (const auto& bridge : rack_resources->bridges)
            if (bridge) bridge->set_assigned(true);
        return;
    }
    for (unsigned index = 0; index < vst_workers.size(); ++index) {
        const auto assigned = std::any_of(rack.slots.begin(), rack.slots.end(),
            [index](const auto& slot) { return slot.worker == index + 1; });
        vst_workers[index].bridge->set_assigned(assigned);
    }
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
        static_cast<Engine*>(context)->running_.store(false, std::memory_order_relaxed);
    }, this);

    restore_mixer();
    current_frame_count.store(jack_get_buffer_size(client));
    load_workers();
    if (jack_activate(client) != 0) return 1;
    restore_hardware_ports(client);

    const int result = run_control_socket(socket_path, running_,
        [this, client](const wire::Request& request) { return handle_command(request, client); },
        [this] { maintain_rack(); });
    connection.reset();
    vst_workers.clear();
    return result;
}
}
