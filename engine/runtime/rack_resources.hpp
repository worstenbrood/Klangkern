#pragma once

#include "rack_history.hpp"
#include "../vst3/host/rack_bridge.hpp"

namespace klangkern {
// Ownership is confined to the control thread. JACK receives a borrowed snapshot.
struct RackResources {
    struct DspPlugin {
        unsigned parameter_count{};
        std::uint32_t float_parameters{};
        std::uint32_t bypass_parameters{};
        decltype(internal_plugins::Plugin::process) process{};
    };
    std::array<DspPlugin, effect_rack::count> plugins{};
    std::array<effect_rack::Plan, effect_rack::channel_count> plans{};
    effect_rack::Plan order{};
    std::array<std::shared_ptr<vst3::RackBridge>, effect_rack::count> bridges{};
    std::array<unsigned, effect_rack::count> plugin_latencies{};
    RackHistory::Storage history{};
    unsigned frames{};
};
}
