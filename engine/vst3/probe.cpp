#include "pluginterfaces/vst/ivstaudioprocessor.h"
#include "pluginterfaces/vst/ivsteditcontroller.h"
#include "pluginterfaces/vst/vstspeaker.h"
#include "public.sdk/source/vst/hosting/hostclasses.h"
#include "public.sdk/source/vst/hosting/module.h"
#include "public.sdk/source/vst/hosting/parameterchanges.h"
#include "public.sdk/source/vst/hosting/plugprovider.h"
#include "public.sdk/source/vst/utility/stringconvert.h"
#include "jack_worker.hpp"
#include "stream_worker.hpp"
#include "block_protocol.hpp"
#include "parameter_layout.hpp"

#include <array>
#include <cmath>
#include <iostream>
#include <stdexcept>
#include <string>

namespace {
using namespace Steinberg;
using namespace Steinberg::Vst;

void require(bool condition, const char* message)
{
    if (!condition)
        throw std::runtime_error(message);
}

void json_string(std::ostream& out, const std::string& value)
{
    constexpr char hex[] = "0123456789abcdef";
    out << '"';
    for (unsigned char c : value) {
        if (c == '"' || c == '\\')
            out << '\\' << static_cast<char>(c);
        else if (c < 0x20)
            out << "\\u00" << hex[c >> 4] << hex[c & 15];
        else
            out << static_cast<char>(c);
    }
    out << '"';
}

void write_buses(IComponent& component, BusDirection direction)
{
    std::cout << '[';
    for (int32 index = 0; index < component.getBusCount(kAudio, direction); ++index) {
        BusInfo bus{};
        require(component.getBusInfo(kAudio, direction, index, bus) == kResultOk, "Cannot read VST3 audio bus");
        if (index) std::cout << ',';
        std::cout << "{\"name\":";
        json_string(std::cout, StringConvert::convert(bus.name));
        std::cout << ",\"channels\":" << bus.channelCount << '}';
    }
    std::cout << ']';
}

void write_catalog(const VST3::Hosting::ClassInfo& info, IComponent& component, IEditController& controller)
{
    const auto layout = vst3::parameter_layout(controller);
    std::cout << "{\"id\":";
    json_string(std::cout, info.ID().toString());
    std::cout << ",\"name\":";
    json_string(std::cout, info.name());
    std::cout << ",\"format\":\"vst3\",\"inputs\":";
    write_buses(component, kInput);
    std::cout << ",\"outputs\":";
    write_buses(component, kOutput);
    std::cout << ",\"parameters\":[";
    for (unsigned index = 0; index < layout.size; ++index) {
        if (index) std::cout << ',';
        const auto& parameter = layout.entries[index];
        const auto title = StringConvert::convert(parameter.title);
        const auto unit = StringConvert::convert(parameter.units);
        const auto start = controller.normalizedParamToPlain(parameter.id, 0);
        const auto end = controller.normalizedParamToPlain(parameter.id, 1);
        const auto initial = controller.normalizedParamToPlain(parameter.id, parameter.defaultNormalizedValue);
        require(std::isfinite(start) && std::isfinite(end) && std::isfinite(initial)
                && parameter.defaultNormalizedValue >= 0 && parameter.defaultNormalizedValue <= 1
                && parameter.stepCount >= 0,
            "Non-finite VST3 parameter metadata");
        const bool bypass = (parameter.flags & ParameterInfo::kIsBypass) != 0;
        const char* type = parameter.stepCount == 0 ? "float" : bypass && parameter.stepCount == 1 ? "boolean" : "integer";
        std::cout << "{\"id\":" << parameter.id << ",\"name\":";
        json_string(std::cout, title);
        std::cout << ",\"type\":\"" << type << "\",\"min\":" << std::fmin(start, end)
                  << ",\"max\":" << std::fmax(start, end) << ",\"default\":" << initial
                  << ",\"defaultNormalized\":" << parameter.defaultNormalizedValue << ",\"steps\":" << parameter.stepCount
                  << ",\"hostBypass\":" << (bypass && parameter.stepCount == 1 ? "true" : "false")
                  << ",\"readOnly\":" << ((parameter.flags & ParameterInfo::kIsReadOnly) ? "true" : "false")
                  << ",\"unit\":";
        json_string(std::cout, unit);
        std::cout << '}';
    }
    std::cout << "]}\n";
}

// Offline fixture for Steinberg's free ADelay example. ADelay is a pure delay.
void verify_adelay(IComponent& component, IEditController& controller)
{
    constexpr int frames = 128;
    constexpr int sample_rate = 48000;
    const FUnknownPtr<IAudioProcessor> processor(&component);
    require(processor && processor->canProcessSampleSize(kSample32) == kResultOk, "VST3 float processing unavailable");
    require(component.getBusCount(kAudio, kInput) == 1 && component.getBusCount(kAudio, kOutput) == 1,
        "Expected one input and one output bus");
    SpeakerArrangement stereo = SpeakerArr::kStereo;
    require(processor->setBusArrangements(&stereo, 1, &stereo, 1) == kResultOk, "Stereo arrangement unsupported");
    ProcessSetup setup{kOffline, kSample32, frames, sample_rate};
    require(processor->setupProcessing(setup) == kResultOk, "Could not configure VST3 processor");
    require(component.activateBus(kAudio, kInput, 0, true) == kResultOk
        && component.activateBus(kAudio, kOutput, 0, true) == kResultOk, "Could not activate audio buses");
    require(component.setActive(true) == kResultOk, "Could not activate VST3");
    require(processor->setProcessing(true) == kResultOk, "Could not start VST3 DSP");

    ParameterInfo delay{};
    bool found = false;
    for (int32 index = 0; index < controller.getParameterCount(); ++index) {
        if (controller.getParameterInfo(index, delay) == kResultOk && StringConvert::convert(delay.title) == "Delay") {
            found = true;
            break;
        }
    }
    require(found, "Could not find the ADelay time parameter");

    std::array<std::array<float, frames>, 2> input{}, output{};
    Sample32* input_channels[]{input[0].data(), input[1].data()};
    Sample32* output_channels[]{output[0].data(), output[1].data()};
    AudioBusBuffers input_bus{}, output_bus{};
    input_bus.numChannels = output_bus.numChannels = 2;
    input_bus.channelBuffers32 = input_channels;
    output_bus.channelBuffers32 = output_channels;
    ProcessData data{};
    data.processMode = kOffline;
    data.symbolicSampleSize = kSample32;
    data.numSamples = frames;
    data.numInputs = data.numOutputs = 1;
    data.inputs = &input_bus;
    data.outputs = &output_bus;
    ParameterChanges changes(1);
    data.inputParameterChanges = &changes;

    for (const int delay_samples : {240, 480}) {
        // Mid-sample target avoids truncating to the preceding frame.
        const ParamValue normalized = (delay_samples + .25) / sample_rate;
        require(controller.setParamNormalized(delay.id, normalized) == kResultOk, "Controller rejected delay time");
        int32 index{};
        auto* queue = changes.addParameterData(delay.id, index);
        require(queue && queue->addPoint(0, normalized, index) == kResultOk, "Could not queue delay time");
        input[0][0] = .5f;
        input[1][0] = .25f;
        int detected = -1;
        for (int frame = 0; frame < 8 * frames; frame += frames) {
            require(processor->process(data) == kResultOk, "VST3 process failed");
            changes.clearQueue();
            input[0][0] = input[1][0] = 0;
            for (int i = 0; i < frames; ++i) {
                if (std::fabs(output[0][i]) > .01f) {
                    require(detected == -1 && std::fabs(output[0][i] - .5f) < .001f
                        && std::fabs(output[1][i] - .25f) < .001f, "Unexpected ADelay output");
                    detected = frame + i;
                }
            }
        }
        require(detected == delay_samples, "ADelay did not place the impulse at the requested time");
    }
    processor->setProcessing(false);
    component.setActive(false);
    std::cerr << "ADELAY_OK: stereo impulses at 240 and 480 samples\n";
}
}

int main(int argc, char** argv)
{
    if (argc < 3 || argc > 5) {
        std::cerr << "Usage: klangkern-vst3-probe BUNDLE CLASS [--verify-adelay|--jack|--stream RATE]\n";
        return 2;
    }
    try {
        const std::string mode = argc >= 4 ? argv[3] : "";
        const bool streaming = mode == "--stream";
        const bool scanning = std::string(argv[2]) == "--scan" && argc == 3;
        require(streaming ? argc == 5 : argc <= 4 && (mode.empty() || mode == "--verify-adelay" || mode == "--jack"),
            "Unknown VST3 mode or invalid arguments");
        unsigned rate = 0;
        if (streaming) {
            std::size_t end;
            const auto value = std::stoul(argv[4], &end);
            require(end == std::string(argv[4]).size() && value >= 8000 && value <= 192000, "Invalid sample rate");
            rate = static_cast<unsigned>(value);
        }
        const bool verify = mode == "--verify-adelay";
        require(!verify || (std::string(argv[2]) == "ADelay" && std::string(argv[3]) == "--verify-adelay"),
            "Impulse verification supports ADelay only");
        HostApplication host;
        PluginContextFactory::instance().setPluginContext(&host);
        std::string error;
        auto module = VST3::Hosting::Module::create(argv[1], error);
        if (!module)
            throw std::runtime_error(error);
        auto factory = module->getFactory();
        factory.setHostContext(&host);
        for (const auto& info : factory.classInfos()) {
            if (info.category() != kVstAudioEffectClass ||
                (!scanning && (streaming ? info.ID().toString() != argv[2] : info.name() != argv[2])))
                continue;
            try {
                auto provider = owned(new PlugProvider(factory, info));
                require(provider->initialize(), "Could not initialize VST3 class");
                const auto component = provider->getComponentPtr();
                const auto controller = provider->getControllerPtr();
                require(component && controller, "VST3 component or controller unavailable");
                if (streaming)
                    return run_vst3_stream(*component, *controller, rate);
                if (verify)
                    verify_adelay(*component, *controller);
                write_catalog(info, *component, *controller);
                if (mode == "--jack")
                    return run_vst3_jack(*component, *controller);
                if (!scanning) return 0;
            } catch (const std::exception& error) {
                if (!scanning) throw;
                std::cerr << info.name() << ": " << error.what() << '\n';
            }
        }
        if (scanning) return 0;
        throw std::runtime_error("VST3 audio effect class not found");
    } catch (const std::exception& error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
