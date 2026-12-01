#include "stream_worker.hpp"
#include "../protocol/block_protocol.hpp"
#include "parameter_layout.hpp"
#include "pluginterfaces/vst/ivstaudioprocessor.h"
#include "pluginterfaces/vst/ivsteditcontroller.h"
#include "pluginterfaces/vst/vstspeaker.h"
#include "public.sdk/source/vst/hosting/parameterchanges.h"

#include <algorithm>
#include <array>
#include <cmath>
#include <iostream>
#include <stdexcept>

namespace {
using namespace Steinberg;
using namespace Steinberg::Vst;

template<class Value>
bool read(Value* value, unsigned count = 1)
{
    return static_cast<bool>(std::cin.read(reinterpret_cast<char*>(value), sizeof(Value) * count));
}

template<class Value>
bool write(const Value* value, unsigned count = 1)
{
    return static_cast<bool>(std::cout.write(reinterpret_cast<const char*>(value), sizeof(Value) * count).flush());
}

class PluginProcessor {
public:
    PluginProcessor(IComponent& component, IEditController& controller, unsigned sample_rate)
        : component(component), processor(&component), layout(vst3::parameter_layout(controller))
    {
        applied.fill(-1.f);
        if (!processor || component.getBusCount(kAudio, kInput) != 1
            || component.getBusCount(kAudio, kOutput) != 1 || processor->canProcessSampleSize(kSample32) != kResultOk)
            throw std::runtime_error("VST3 requires one float audio bus per direction");

        SpeakerArrangement arrangement = SpeakerArr::kStereo;
        channels = 2;
        if (processor->setBusArrangements(&arrangement, 1, &arrangement, 1) != kResultOk) {
            arrangement = SpeakerArr::kMono;
            channels = 1;
            if (processor->setBusArrangements(&arrangement, 1, &arrangement, 1) != kResultOk)
                throw std::runtime_error("Expected symmetric stereo or mono VST3 buses");
        }
        ProcessSetup setup{kRealtime, kSample32, vst3::maximum_frames, static_cast<double>(sample_rate)};
        if (processor->setupProcessing(setup) != kResultOk
            || component.activateBus(kAudio, kInput, 0, true) != kResultOk
            || component.activateBus(kAudio, kOutput, 0, true) != kResultOk
            || component.setActive(true) != kResultOk)
            throw std::runtime_error("Could not activate VST3");
        const auto started = processor->setProcessing(true);
        if (started != kResultOk && started != kNotImplemented) {
            component.setActive(false);
            throw std::runtime_error("Could not start VST3");
        }
    }

    ~PluginProcessor()
    {
        processor->setProcessing(false);
        component.setActive(false);
    }

    bool process(const vst3::Request& request)
    {
        std::copy_n(input[0].begin(), request.frames, input[1].begin());
        Sample32* in[]{input[0].data(), input[1].data()};
        Sample32* out[]{output[0].data(), output[1].data()};
        AudioBusBuffers input_bus{}, output_bus{};
        input_bus.numChannels = output_bus.numChannels = channels;
        input_bus.channelBuffers32 = in;
        output_bus.channelBuffers32 = out;
        ProcessData data{};
        data.processMode = kRealtime;
        data.symbolicSampleSize = kSample32;
        data.numSamples = request.frames;
        data.numInputs = data.numOutputs = 1;
        data.inputs = &input_bus;
        data.outputs = &output_bus;
        data.inputParameterChanges = &changes;
        for (unsigned i = 0; i < layout.size; ++i) {
            const auto& parameter = layout.entries[i];
            const bool host_bypass = (parameter.flags & ParameterInfo::kIsBypass) && parameter.stepCount == 1;
            const float value = host_bypass ? 0.f : request.parameters[i];
            if (value == applied[i]) continue;
            int32 index{};
            auto* queue = changes.addParameterData(parameter.id, index);
            if (!queue || queue->addPoint(0, value, index) != kResultOk) return false;
            applied[i] = value;
        }
        const auto result = processor->process(data);
        changes.clearQueue();
        return result == kResultOk;
    }

    using Audio = std::array<std::array<float, vst3::maximum_frames>, 2>;
    Audio input{}, output{};

private:
    IComponent& component;
    FUnknownPtr<IAudioProcessor> processor;
    vst3::ParameterLayout layout;
    ParameterChanges changes{vst3::maximum_parameters};
    std::array<float, vst3::maximum_parameters> applied{};
    unsigned channels{};
};
}

int run_vst3_stream(IComponent& component, IEditController& controller, unsigned sample_rate)
{
    PluginProcessor delay(component, controller, sample_rate);
    if (!write(&vst3::ready)) return 1;
    vst3::Request request{};
    while (read(&request)) {
        if (!request.frames || request.frames > vst3::maximum_frames || std::any_of(request.parameters.begin(), request.parameters.end(),
                [](float value) { return !std::isfinite(value) || value < 0.f || value > 1.f; })
            || !read(delay.input[0].data(), request.frames) || !delay.process(request))
            return 1;
        if (!write(delay.output[0].data(), request.frames)) return 1;
    }
    return std::cin.eof() ? 0 : 1;
}
