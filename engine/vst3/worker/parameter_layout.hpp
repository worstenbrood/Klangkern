#pragma once

#include "../protocol/block_protocol.hpp"
#include "pluginterfaces/vst/ivsteditcontroller.h"

#include <algorithm>
#include <array>
#include <stdexcept>

namespace vst3 {
struct ParameterLayout {
    std::array<Steinberg::Vst::ParameterInfo, maximum_parameters> entries{};
    unsigned size{};
};

inline ParameterLayout parameter_layout(Steinberg::Vst::IEditController& controller)
{
    using Steinberg::Vst::ParameterInfo;
    ParameterLayout layout;
    const auto count = controller.getParameterCount();
    constexpr int maximum_reported_parameters = 4096;
    if (count < 0 || count > maximum_reported_parameters) throw std::runtime_error("Invalid VST3 parameter count");
    for (int i = 0; i < count; ++i) {
        ParameterInfo parameter{};
        if (controller.getParameterInfo(i, parameter) != Steinberg::kResultOk
            || (parameter.flags & (ParameterInfo::kIsHidden | ParameterInfo::kIsReadOnly))) continue;
        if (layout.size == maximum_parameters) throw std::runtime_error("Too many editable VST3 parameters");
        layout.entries[layout.size++] = parameter;
    }
    std::sort(layout.entries.begin(), layout.entries.begin() + layout.size,
        [](const auto& a, const auto& b) { return a.id < b.id; });
    return layout;
}
}
