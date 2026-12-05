#pragma once

#include "../dsp/equalizer.hpp"
#include "../routing/effect_rack.hpp"
#include "../routing/hardware_port_settings.hpp"
#include "../vst3/host/rack_bridge.hpp"
#include "engine_config.hpp"
#include "patch_fade.hpp"
#include "rack_history.hpp"
#include "rack_resources.hpp"
#include "control.pb.h"

#include <jack/jack.h>
#include <array>
#include <atomic>
#include <csignal>
#include <memory>
#include <string>
#include <vector>

namespace klangkern {
namespace wire = control;

/// Owns the mixer state shared by the JACK callback and the serial control loop.
class Engine {
public:
    explicit Engine(std::atomic<bool>& running) noexcept : running_(running) {}
    int run(const char* socket_path);

private:
    static constexpr auto channel_count = engine_config::channel_count;
    static_assert(std::atomic<float>::is_always_lock_free);
    static_assert(std::atomic<unsigned>::is_always_lock_free);
    static_assert(std::atomic<bool>::is_always_lock_free);

    bool register_ports(jack_client_t* client);
    void restore_mixer();
    void load_workers();
    int process(jack_nframes_t frame_count) noexcept;

    void restore_hardware_ports(jack_client_t* client);
    const char* set_physical_playback(jack_client_t* client, unsigned channel, bool connect);
    const char* save_hardware_port(jack_client_t* client, bool capture, unsigned channel, const std::string& target);

    bool assign_workers(effect_rack::Rack& next, RackResources& resources, bool require_ready);
    void update_worker_assignments() noexcept;
    void size_history(const effect_rack::Rack&, RackResources&);
    unsigned publish_rack(std::unique_ptr<RackResources>);
    void maintain_rack();
    bool output_is_settled_muted(unsigned channel);
    bool begin_patch_fade(unsigned outputs);
    bool uses_input(unsigned output, unsigned input);
    wire::Error update_channel(const wire::ChannelUpdate& command, jack_client_t* client);
    wire::Reply update_rack(const wire::Rack& message);
    wire::Reply update_vst3_catalog(const wire::Vst3CatalogUpdate& message);
    static google::protobuf::RepeatedPtrField<wire::Plugin>
    effect_catalog(const std::deque<internal_plugins::ExternalPlugin>& external);
    google::protobuf::RepeatedPtrField<wire::Plugin> catalog_metadata;
    wire::Reply handle_command(const wire::Request& request, jack_client_t* client);
    wire::Reply status_reply(jack_client_t* client);
    void write_rack(wire::Rack& message) const;

    std::atomic<bool>& running_;

    std::array<jack_port_t*, channel_count> inputs{}, outputs{};
    std::array<std::atomic<float>, channel_count> gains{}, volumes{}, input_peaks{}, output_peaks{};
    std::array<std::atomic<unsigned>, channel_count> sources{};
    std::array<std::array<std::atomic<float>, ThreeBandEqualizer::band_count>, channel_count> eq_gains{};
    std::array<ThreeBandEqualizer::Gains, channel_count> eq_decibels{}; // Control thread only.
    std::array<std::atomic<bool>, channel_count> mutes{};
    std::array<std::atomic<unsigned>, channel_count> mute_generations{}, settled_mute_generations{};
    std::atomic<unsigned> solo_mask{0};
    std::atomic<unsigned> xruns{0};
    HardwarePortSettings<channel_count> hardware_settings; // Control thread only.
    effect_rack::Rack rack;
    effect_rack::Exchange rack_exchange;
    unsigned rack_revision{};
    struct VstWorker {
        unsigned kind;
        std::shared_ptr<vst3::RackBridge> bridge;
    };
    std::vector<VstWorker> vst_workers;
    std::string worker_socket;
    unsigned worker_serial{};
    std::unique_ptr<RackResources> rack_resources;
    std::vector<std::pair<unsigned, std::unique_ptr<RackResources>>> retired_racks;
    std::atomic<unsigned> consumed_rack_version{}, current_frame_count{};
    std::array<std::atomic<unsigned>, channel_count> topology_versions{};
    PatchFade<channel_count> patch_fade;

    // Only the audio callback uses these values to carry the ramp between blocks.
    std::array<float, channel_count> levels{};
    std::array<unsigned, channel_count> previous_sources{};
    std::array<ThreeBandEqualizer, channel_count> equalizers{};
    effect_rack::Rack audio_rack, next_rack;
    effect_rack::Plan rack_order;
    RackHistory rack_history;
    const RackResources* audio_resources{};
    RackHistory::Delays rack_delays{};
    unsigned history_inputs{};
    struct VstSlot {
        vst3::RackBridge* bridge{};
        unsigned first_sequence{};
        unsigned input_delay{};
        unsigned plugin_latency{};
        bool has_input{};
        bool transport_active{};
        bool wet_paused{};
    };
    std::array<VstSlot, effect_rack::count> vst_slots{};
    unsigned vst_sequence{};
    unsigned previous_frame_count{};
    unsigned audio_rack_version{};
    std::array<float, effect_rack::count> rack_mix{};
    std::array<internal_plugins::Values, effect_rack::count> rack_parameters{};
};
}
