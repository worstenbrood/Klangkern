#pragma once

namespace Steinberg::Vst {
class IComponent;
class IEditController;
}

int run_vst3_stream(Steinberg::Vst::IComponent&, Steinberg::Vst::IEditController&, unsigned sample_rate);
