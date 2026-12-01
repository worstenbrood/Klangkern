#pragma once

namespace Steinberg::Vst {
class IComponent;
class IEditController;
}

int run_vst3_jack(Steinberg::Vst::IComponent& component, Steinberg::Vst::IEditController& controller);
