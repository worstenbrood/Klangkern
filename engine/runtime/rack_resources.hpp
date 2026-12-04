#pragma once

#include "rack_history.hpp"
#include "../vst3/host/rack_bridge.hpp"

namespace klangkern {
// Ownership is confined to the control thread. JACK receives a borrowed snapshot.
struct RackResources {
    std::array<std::shared_ptr<vst3::RackBridge>, effect_rack::count> bridges{};
    std::array<unsigned, effect_rack::count> plugin_latencies{};
    RackHistory::Storage history{};
    unsigned frames{};
};
}
