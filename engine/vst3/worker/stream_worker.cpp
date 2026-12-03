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

        BusInfo input_info{}, output_info{};
        if (component.getBusInfo(kAudio, kInput, 0, input_info) != kResultOk
            || component.getBusInfo(kAudio, kOutput, 0, output_info) != kResultOk
            || (input_info.channelCount != 1 && input_info.channelCount != 2)
            || (output_info.channelCount != 1 && output_info.channelCount != 2))
            throw std::runtime_error("Expected mono or stereo VST3 audio buses");
        input_channels = input_info.channelCount;
        output_channels = output_info.channelCount;
        auto output_arrangement = output_channels == 2 ? SpeakerArr::kStereo : SpeakerArr::kMono;
        auto input_arrangement = input_channels == 2 ? SpeakerArr::kStereo : SpeakerArr::kMono;
        if (processor->setBusArrangements(&input_arrangement, 1, &output_arrangement, 1) != kResultOk)
            throw std::runtime_error("VST3 rejected its advertised bus layout");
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
        Sample32* in[]{input[0].data(), input[1].data()};
        Sample32* out[]{output[0].data(), output[1].data()};
        AudioBusBuffers input_bus{}, output_bus{};
        input_bus.numChannels = input_channels;
        output_bus.numChannels = output_channels;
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
        // DPF processors require an output parameter sink even when the host
        // does not expose their output-only parameters.
        data.outputParameterChanges = &output_changes;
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
        output_changes.clearQueue();
        if (output_channels == 1)
            std::copy_n(output[0].begin(), request.frames, output[1].begin());
        return result == kResultOk;
    }

    using Audio = std::array<std::array<float, vst3::maximum_frames>, 2>;
    Audio input{}, output{};
    std::uint32_t latency() const { return processor->getLatencySamples(); }

private:
    IComponent& component;
    FUnknownPtr<IAudioProcessor> processor;
    vst3::ParameterLayout layout;
    ParameterChanges changes{vst3::maximum_parameters};
    ParameterChanges output_changes{vst3::maximum_parameters};
    std::array<float, vst3::maximum_parameters> applied{};
    unsigned input_channels{}, output_channels{};
};
}

int run_vst3_stream(IComponent& component, IEditController& controller, unsigned sample_rate)
{
    PluginProcessor delay(component, controller, sample_rate);
    if (!write(&vst3::ready_with_latency)) return 1;
    vst3::Request request{};
    while (read(&request)) {
        if (!request.frames || request.frames > vst3::maximum_frames || std::any_of(request.parameters.begin(), request.parameters.end(),
                [](float value) { return !std::isfinite(value) || value < 0.f || value > 1.f; })
            || !read(delay.input[0].data(), request.frames) || !read(delay.input[1].data(), request.frames)
            || !delay.process(request))
            return 1;
        const auto latency = delay.latency();
        if (latency > vst3::maximum_plugin_latency) {
            std::cerr << "VST3 latency exceeds the host limit: " << latency << " samples\n";
            return 1;
        }
        if (!write(&latency) || !write(delay.output[0].data(), request.frames)
            || !write(delay.output[1].data(), request.frames)) return 1;
    }
    return std::cin.eof() ? 0 : 1;
}
