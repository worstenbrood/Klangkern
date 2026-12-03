#define WIN32_LEAN_AND_MEAN
#include <windows.h>

#include "pluginterfaces/base/ipluginbase.h"
#include "pluginterfaces/vst/ivstaudioprocessor.h"
#include "pluginterfaces/vst/ivstcomponent.h"
#include "pluginterfaces/vst/ivstparameterchanges.h"

#include <algorithm>
#include <array>
#include <cmath>
#include <cstring>
#include <deque>
#include <iostream>
#include <memory>
#include <stdexcept>
#include <utility>
#include <vector>

namespace {
using namespace Steinberg;
using namespace Steinberg::Vst;

constexpr int channels = 2;
constexpr int frames = 128;
constexpr double rate = 48000;
constexpr float impulse = 0.25f;

void check(bool success, const char* message) {
    if (!success) {
        throw std::runtime_error(message);
    }
}

template <typename Interface>
auto adopt(Interface* object) {
    return std::unique_ptr<Interface, void (*)(Interface*)>(
        object, [](Interface* value) { value->release(); });
}

template <typename Interface, const int8* interface_id>
class ProbeInterface : public Interface {
public:
    tresult PLUGIN_API queryInterface(const TUID iid, void** object) final {
        *object = nullptr;
        if (std::memcmp(iid, INLINE_UID_OF(FUnknown), sizeof(TUID)) != 0
            && std::memcmp(iid, interface_id, sizeof(TUID)) != 0) {
            return kNoInterface;
        }
        *object = static_cast<Interface*>(this);
        addRef();
        return kResultOk;
    }

    uint32 PLUGIN_API addRef() final { return 1; }
    uint32 PLUGIN_API release() final { return 1; }
};

class OutputQueue final : public ProbeInterface<IParamValueQueue, INLINE_UID_OF(IParamValueQueue)> {
public:
    explicit OutputQueue(ParamID id) : id_(id) {}

    ParamID PLUGIN_API getParameterId() override { return id_; }
    int32 PLUGIN_API getPointCount() override { return static_cast<int32>(points_.size()); }
    tresult PLUGIN_API getPoint(int32 index, int32& offset, ParamValue& value) override {
        if (index < 0 || index >= getPointCount()) {
            return kInvalidArgument;
        }
        const auto& point = points_[index];
        offset = point.first;
        value = point.second;
        return kResultOk;
    }

    tresult PLUGIN_API addPoint(int32 offset, ParamValue value, int32& index) override {
        index = getPointCount();
        points_.emplace_back(offset, value);
        return kResultOk;
    }

private:
    ParamID id_;
    std::vector<std::pair<int32, ParamValue>> points_;
};

class OutputParameters final : public ProbeInterface<IParameterChanges, INLINE_UID_OF(IParameterChanges)> {
public:
    int32 PLUGIN_API getParameterCount() override { return static_cast<int32>(queues_.size()); }
    IParamValueQueue* PLUGIN_API getParameterData(int32 index) override {
        return index >= 0 && index < getParameterCount() ? &queues_[index] : nullptr;
    }

    IParamValueQueue* PLUGIN_API addParameterData(const ParamID& id, int32& index) override {
        for (index = 0; index < getParameterCount(); ++index) {
            if (queues_[index].getParameterId() == id) {
                return &queues_[index];
            }
        }
        queues_.emplace_back(id);
        return &queues_.back();
    }

private:
    std::deque<OutputQueue> queues_;
};

void process(IComponent& component) {
    check(component.initialize(nullptr) == kResultOk, "Cannot initialize VST3 component");
    void* interface = nullptr;
    check(component.queryInterface(INLINE_UID_OF(IAudioProcessor), &interface) == kResultOk
              && interface,
          "VST3 component has no audio processor");
    const auto processor = adopt(static_cast<IAudioProcessor*>(interface));
    check(component.getBusCount(kAudio, kInput) == 1
              && component.getBusCount(kAudio, kOutput) == 1,
          "The test needs one input and one output bus");
    SpeakerArrangement stereo = SpeakerArr::kStereo;
    check(processor->setBusArrangements(&stereo, 1, &stereo, 1) == kResultOk,
          "Cannot arrange stereo buses");
    check(component.activateBus(kAudio, kInput, 0, true) == kResultOk
              && component.activateBus(kAudio, kOutput, 0, true) == kResultOk,
          "Cannot activate audio buses");
    ProcessSetup setup{kOffline, kSample32, frames, rate};
    check(processor->setupProcessing(setup) == kResultOk, "Cannot configure audio processing");
    check(component.setActive(true) == kResultOk, "Cannot activate audio component");
    check(processor->setProcessing(true) == kResultOk, "Cannot start audio processing");

    std::array<std::array<float, frames>, channels> input{}, output{};
    std::array<float*, channels> input_data{input[0].data(), input[1].data()};
    std::array<float*, channels> output_data{output[0].data(), output[1].data()};
    input[0][0] = impulse;
    input[1][0] = -impulse;
    AudioBusBuffers input_bus{}, output_bus{};
    input_bus.numChannels = output_bus.numChannels = channels;
    input_bus.channelBuffers32 = input_data.data();
    output_bus.channelBuffers32 = output_data.data();
    OutputParameters output_parameters;
    ProcessData data{};
    data.processMode = kOffline;
    data.symbolicSampleSize = kSample32;
    data.numSamples = frames;
    data.numInputs = data.numOutputs = 1;
    data.inputs = &input_bus;
    data.outputs = &output_bus;
    data.outputParameterChanges = &output_parameters;
    check(processor->process(data) == kResultOk, "VST3 rejected audio block");
    for (const auto& channel : output) {
        check(std::all_of(channel.begin(), channel.end(), [](float sample) {
                  return std::isfinite(sample);
              }),
              "VST3 returned non-finite audio");
        check(std::any_of(channel.begin(), channel.end(), [](float sample) {
                  return sample != 0.0f;
              }),
              "VST3 returned a silent channel");
    }
    processor->setProcessing(false);
    component.setActive(false);
    component.terminate();
    std::cout << "AUDIO_OK " << frames << " stereo frames at " << rate
              << " Hz, first output " << output[0][0] << " " << output[1][0] << '\n';
}
}  // namespace

int wmain(int argc, wchar_t** argv) {
    if (argc != 2) {
        std::cerr << "Usage: windows-vst3-probe.exe PATH_TO_WINDOWS_VST_MODULE\n";
        return 2;
    }
    try {
        const auto module = LoadLibraryW(argv[1]);
        if (!module) {
            std::cerr << "LoadLibraryW failed, Win32 error " << GetLastError() << '\n';
            return 1;
        }
        using GetFactory = IPluginFactory* (PLUGIN_API*)();
        const auto get_factory = reinterpret_cast<GetFactory>(GetProcAddress(module, "GetPluginFactory"));
        if (!get_factory && GetProcAddress(module, "VSTPluginMain")) {
            std::cout << "VST2_EXPORT_OK (module loaded, VSTPluginMain found)\n";
            return 0;
        }
        check(get_factory != nullptr, "Windows module has no supported VST entry point");
        using Init = bool (PLUGIN_API*)();
        const auto init = reinterpret_cast<Init>(GetProcAddress(module, "InitDll"));
        check(!init || init(), "VST3 InitDll failed");
        const auto factory = adopt(get_factory());
        check(factory != nullptr, "VST3 returned no plugin factory");
        for (int32 index = 0; index < factory->countClasses(); ++index) {
            PClassInfo info{};
            if (factory->getClassInfo(index, &info) != kResultOk
                || std::strcmp(info.category, kVstAudioEffectClass) != 0) {
                continue;
            }
            void* instance = nullptr;
            check(factory->createInstance(info.cid, INLINE_UID_OF(IComponent), &instance) == kResultOk
                      && instance,
                  "Cannot instantiate VST3 audio class");
            auto component = adopt(static_cast<IComponent*>(instance));
            std::cout << "CLASS " << info.name << std::endl;
            process(*component);
            return 0;
        }
        throw std::runtime_error("No VST3 audio effect class found");
    } catch (const std::exception& error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
