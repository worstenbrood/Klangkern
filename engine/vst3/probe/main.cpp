#include "pluginterfaces/vst/ivstaudioprocessor.h"
#include "pluginterfaces/vst/ivsteditcontroller.h"
#include "pluginterfaces/vst/vstspeaker.h"
#include "public.sdk/source/vst/hosting/hostclasses.h"
#include "public.sdk/source/vst/hosting/module.h"
#include "public.sdk/source/vst/hosting/parameterchanges.h"
#include "public.sdk/source/vst/hosting/plugprovider.h"
#include "public.sdk/source/vst/utility/stringconvert.h"
#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#else
#include "../worker/jack_worker.hpp"
#endif
#include "../worker/stream_worker.hpp"
#include "../worker/parameter_layout.hpp"
#include "../protocol/worker_protocol.hpp"
#ifdef KLANGKERN_VST3_EDITOR
#include "../worker/editor_window.hpp"
#endif

#include <array>
#include <cmath>
#include <cstdio>
#include <iostream>
#include <stdexcept>
#include <string>

namespace {
using namespace Steinberg;
using namespace Steinberg::Vst;

constexpr unsigned minimum_stream_sample_rate = 8000;
constexpr unsigned maximum_stream_sample_rate = 192000;

void require(bool condition, const char* message)
{
    if (!condition)
        throw std::runtime_error(message);
}

void write_buses(IComponent& component, BusDirection direction,
    google::protobuf::RepeatedPtrField<klangkern::vst3worker::Bus>& buses)
{
    for (int32 index = 0; index < component.getBusCount(kAudio, direction); ++index) {
        BusInfo bus{};
        require(component.getBusInfo(kAudio, direction, index, bus) == kResultOk, "Cannot read VST3 audio bus");
        auto* entry = buses.Add();
        entry->set_name(StringConvert::convert(bus.name));
        entry->set_channels(bus.channelCount);
    }
}

void write_catalog(const VST3::Hosting::ClassInfo& info, IComponent& component, IEditController& controller)
{
    const auto layout = vst3::parameter_layout(controller);
    klangkern::vst3worker::Reply reply;
    auto* plugin = reply.mutable_plugin();
    plugin->set_class_id(info.ID().toString());
    plugin->set_name(info.name());
    write_buses(component, kInput, *plugin->mutable_inputs());
    write_buses(component, kOutput, *plugin->mutable_outputs());
    for (unsigned index = 0; index < layout.size; ++index) {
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
        auto* entry = plugin->add_parameters();
        entry->set_id(parameter.id);
        entry->set_name(title);
        entry->set_unit(unit);
        entry->set_minimum(std::fmin(start, end));
        entry->set_maximum(std::fmax(start, end));
        entry->set_default_plain(initial);
        entry->set_default_normalized(parameter.defaultNormalizedValue);
        entry->set_steps(parameter.stepCount);
        entry->set_host_bypass(bypass && parameter.stepCount == 1);
    }
    vst3_wire::write(reply);
}

// Offline fixture for stereo delays with a normalized 0–1 second time control.
void verify_delay(IComponent& component, IEditController& controller, const std::string& parameter_name)
{
    constexpr int frames = 128;
    constexpr int sample_rate = 48000;
    constexpr std::array delay_samples_to_verify{240, 480};
    constexpr int verification_blocks = 8;
    constexpr double sub_sample_offset = .25;
    constexpr float left_impulse = .5f;
    constexpr float right_impulse = .25f;
    constexpr float detection_threshold = .01f;
    constexpr float impulse_tolerance = .001f;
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
        if (controller.getParameterInfo(index, delay) == kResultOk && StringConvert::convert(delay.title) == parameter_name) {
            found = true;
            break;
        }
    }
    require(found, "Could not find the requested delay time parameter");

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

    for (const int delay_samples : delay_samples_to_verify) {
        // Mid-sample target avoids truncating to the preceding frame.
        const ParamValue normalized = (delay_samples + sub_sample_offset) / sample_rate;
        require(controller.setParamNormalized(delay.id, normalized) == kResultOk, "Controller rejected delay time");
        int32 index{};
        auto* queue = changes.addParameterData(delay.id, index);
        require(queue && queue->addPoint(0, normalized, index) == kResultOk, "Could not queue delay time");
        input[0][0] = left_impulse;
        input[1][0] = right_impulse;
        int detected = -1;
        for (int frame = 0; frame < verification_blocks * frames; frame += frames) {
            require(processor->process(data) == kResultOk, "VST3 process failed");
            changes.clearQueue();
            input[0][0] = input[1][0] = 0;
            for (int i = 0; i < frames; ++i) {
                if (std::fabs(output[0][i]) > detection_threshold) {
                    require(detected == -1 && std::fabs(output[0][i] - left_impulse) < impulse_tolerance
                        && std::fabs(output[1][i] - right_impulse) < impulse_tolerance, "Unexpected delay output");
                    detected = frame + i;
                }
            }
        }
        require(detected == delay_samples, "Delay did not place the impulse at the requested time");
    }
    processor->setProcessing(false);
    component.setActive(false);
    std::cerr << "DELAY_OK: stereo impulses at " << delay_samples_to_verify.front() << " and "
              << delay_samples_to_verify.back() << " samples\n";
}
}

static int run_plugin(int argc, const char* const* argv)
{
    if (argc < 3 || argc > 5) {
        std::cerr << "Usage: klangkern-vst3-probe BUNDLE --scan | BUNDLE CLASS [--verify-delay PARAMETER|--jack|--stream RATE|--editor]\n";
        return 2;
    }
    try {
        const std::string mode = argc >= 4 ? argv[3] : "";
        const bool streaming = mode == "--stream";
        const bool editor = mode == "--editor";
#ifndef KLANGKERN_VST3_EDITOR
        require(!editor, "The probe was built without editor support");
#endif
        const bool verify = mode == "--verify-delay";
        const bool scanning = std::string(argv[2]) == "--scan" && argc == 3;
        require(streaming || verify ? argc == 5 : argc <= 4 && (mode.empty() || mode == "--jack" || editor),
            "Unknown VST3 mode or invalid arguments");
        unsigned rate = 0;
        if (streaming) {
            std::size_t end;
            const auto value = std::stoul(argv[4], &end);
            require(end == std::string(argv[4]).size() && value >= minimum_stream_sample_rate
                && value <= maximum_stream_sample_rate, "Invalid sample rate");
            rate = static_cast<unsigned>(value);
        }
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
                (!scanning && (streaming || editor ? info.ID().toString() != argv[2] : info.name() != argv[2])))
                continue;
            try {
                auto provider = owned(new PlugProvider(factory, info));
                require(provider->initialize(), "Could not initialize VST3 class");
                const auto component = provider->getComponentPtr();
                const auto controller = provider->getControllerPtr();
                require(component && controller, "VST3 component or controller unavailable");
                if (streaming)
                    return run_vst3_stream(*component, *controller, rate);
#ifdef KLANGKERN_VST3_EDITOR
                if (editor)
                    return run_vst3_editor(*controller);
#endif
                if (verify)
                    verify_delay(*component, *controller, argv[4]);
                write_catalog(info, *component, *controller);
                if (mode == "--jack") {
#ifdef _WIN32
                    throw std::runtime_error("The Windows worker uses the stream protocol");
#else
                    return run_vst3_jack(*component, *controller);
#endif
                }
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

#ifdef _WIN32
static std::unique_ptr<WindowsEditorPlugin> load_windows_editor(const std::string& path, const std::string& id)
{
    struct Plugin final : WindowsEditorPlugin {
        VST3::Hosting::Module::Ptr module;
        IPtr<PlugProvider> provider;
        IEditController& controller() const override { return *provider->getControllerPtr(); }
    };
    static HostApplication host;
    PluginContextFactory::instance().setPluginContext(&host);
    std::string error;
    auto plugin = std::make_unique<Plugin>();
    plugin->module = VST3::Hosting::Module::create(path, error);
    if (!plugin->module) throw std::runtime_error(error);
    auto factory = plugin->module->getFactory();
    factory.setHostContext(&host);
    for (const auto& info : factory.classInfos()) {
        if (info.category() != kVstAudioEffectClass || info.ID().toString() != id) continue;
        plugin->provider = owned(new PlugProvider(factory, info));
        require(plugin->provider->initialize() && plugin->provider->getControllerPtr(),
            "Could not initialize Windows VST3 editor");
        return plugin;
    }
    throw std::runtime_error("VST3 audio effect class not found");
}
#endif

int main(int argc, char** argv)
{
#ifdef _WIN32
    if (_setmode(_fileno(stdin), _O_BINARY) < 0 || _setmode(_fileno(stdout), _O_BINARY) < 0)
        return 1;
    if (argc == 2 && std::string(argv[1]) == "--editor-host")
        return run_windows_editor_host(load_windows_editor);
#endif
    return run_plugin(argc, argv);
}
