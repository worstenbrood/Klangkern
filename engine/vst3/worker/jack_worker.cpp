#include "jack_worker.hpp"
#include "../protocol/worker_protocol.hpp"
#include "pluginterfaces/vst/ivstaudioprocessor.h"
#include "pluginterfaces/vst/ivsteditcontroller.h"
#include "pluginterfaces/vst/vstspeaker.h"
#include "public.sdk/source/vst/hosting/parameterchanges.h"

#include <arpa/inet.h>
#include <jack/jack.h>
#include <poll.h>
#include <unistd.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <cerrno>
#include <cmath>
#include <iostream>
#include <memory>
#include <stdexcept>
#include <string>

namespace {
using namespace Steinberg;
using namespace Steinberg::Vst;

constexpr auto client_name = "klangkern_vst3";
constexpr unsigned stereo_channels = 2;
constexpr int32 maximum_parameters = 128;
constexpr int command_poll_ms = 250;
constexpr std::array input_names{"in_l", "in_r"};
constexpr std::array output_names{"out_l", "out_r"};

struct Parameter {
    ParamID id{};
    std::atomic<float> value{};
    float applied{-1.f};
};
static_assert(std::atomic<float>::is_always_lock_free);

class Worker {
public:
    Worker(IComponent& component, IEditController& controller)
        : component(component), processor(&component), changes(maximum_parameters)
    {
        if (!processor || processor->canProcessSampleSize(kSample32) != kResultOk
            || component.getBusCount(kAudio, kInput) != 1 || component.getBusCount(kAudio, kOutput) != 1)
            throw std::runtime_error("Expected a VST3 with one float audio bus per direction");

        const auto count = controller.getParameterCount();
        if (count < 0 || count > maximum_parameters)
            throw std::runtime_error("Unsupported VST3 parameter count");
        for (int32 i = 0; i < count; ++i) {
            ParameterInfo info{};
            if (controller.getParameterInfo(i, info) != kResultOk || (info.flags & ParameterInfo::kIsReadOnly))
                continue;
            if (!std::isfinite(info.defaultNormalizedValue) || info.defaultNormalizedValue < 0
                || info.defaultNormalizedValue > 1)
                throw std::runtime_error("Invalid normalized VST3 default");
            auto& parameter = parameters[parameter_count++];
            parameter.id = info.id;
            parameter.value = static_cast<float>(info.defaultNormalizedValue);
            enqueue(parameter.id, info.defaultNormalizedValue);
        }
        // Every queue that the callback can use has storage for one point now.
        changes.clearQueue();
    }

    ~Worker()
    {
        if (jack_active) jack_deactivate(client.get());
        if (processing) processor->setProcessing(false);
        if (plugin_active) component.setActive(false);
    }

    void start()
    {
        if (!client)
            throw std::runtime_error("Could not open JACK worker client");
        frame_capacity = jack_get_buffer_size(client.get());
        SpeakerArrangement arrangement = SpeakerArr::kStereo;
        if (processor->setBusArrangements(&arrangement, 1, &arrangement, 1) != kResultOk)
            throw std::runtime_error("The worker requires a stereo VST3 arrangement");
        ProcessSetup setup{kRealtime, kSample32, static_cast<int32>(frame_capacity),
            static_cast<double>(jack_get_sample_rate(client.get()))};
        if (processor->setupProcessing(setup) != kResultOk
            || component.activateBus(kAudio, kInput, 0, true) != kResultOk
            || component.activateBus(kAudio, kOutput, 0, true) != kResultOk
            || component.setActive(true) != kResultOk)
            throw std::runtime_error("Could not activate VST3 audio processing");
        plugin_active = true;
        if (processor->setProcessing(true) != kResultOk)
            throw std::runtime_error("Could not start VST3 audio processing");
        processing = true;

        for (unsigned i = 0; i < stereo_channels; ++i) {
            inputs[i] = jack_port_register(client.get(), input_names[i], JACK_DEFAULT_AUDIO_TYPE, JackPortIsInput, 0);
            outputs[i] = jack_port_register(client.get(), output_names[i], JACK_DEFAULT_AUDIO_TYPE, JackPortIsOutput, 0);
            if (!inputs[i] || !outputs[i])
                throw std::runtime_error("Could not register VST3 worker ports");
        }
        jack_on_shutdown(client.get(), [](void* self) { static_cast<Worker*>(self)->online.store(false); }, this);
        if (jack_set_process_callback(client.get(), [](jack_nframes_t frames, void* self) {
                return static_cast<Worker*>(self)->process(frames);
            }, this) != 0 || jack_activate(client.get()) != 0)
            throw std::runtime_error("Could not activate JACK worker");
        jack_active = true;
    }

    bool set_parameter(ParamID id, float value)
    {
        if (!std::isfinite(value) || value < 0 || value > 1)
            return false;
        for (unsigned i = 0; i < parameter_count; ++i) {
            if (parameters[i].id == id) {
                parameters[i].value.store(value, std::memory_order_relaxed);
                return true;
            }
        }
        return false;
    }

    std::atomic<bool> online{true};

private:
    void enqueue(ParamID id, ParamValue value)
    {
        int32 index{};
        auto* queue = changes.addParameterData(id, index);
        queue->addPoint(0, value, index);
    }

    int process(jack_nframes_t frames) noexcept
    {
        AudioBusBuffers input_bus{}, output_bus{};
        std::array<Sample32*, stereo_channels> input_samples{}, output_samples{};
        for (unsigned i = 0; i < stereo_channels; ++i) {
            input_samples[i] = static_cast<Sample32*>(jack_port_get_buffer(inputs[i], frames));
            output_samples[i] = static_cast<Sample32*>(jack_port_get_buffer(outputs[i], frames));
        }
        for (unsigned i = 0; i < parameter_count; ++i) {
            auto& parameter = parameters[i];
            const auto value = parameter.value.load(std::memory_order_relaxed);
            if (value != parameter.applied) {
                enqueue(parameter.id, value);
                parameter.applied = value;
            }
        }
        input_bus.numChannels = output_bus.numChannels = stereo_channels;
        input_bus.channelBuffers32 = input_samples.data();
        output_bus.channelBuffers32 = output_samples.data();
        ProcessData data{};
        data.processMode = kRealtime;
        data.symbolicSampleSize = kSample32;
        data.numSamples = static_cast<int32>(frames);
        data.numInputs = data.numOutputs = 1;
        data.inputs = &input_bus;
        data.outputs = &output_bus;
        data.inputParameterChanges = &changes;
        if (frames > frame_capacity || processor->process(data) != kResultOk) {
            for (auto* output : output_samples)
                std::fill_n(output, frames, 0.f);
        } else {
            for (auto* output : output_samples)
                for (jack_nframes_t i = 0; i < frames; ++i)
                    if (!std::isfinite(output[i])) output[i] = 0.f;
        }
        changes.clearQueue();
        return 0;
    }

    IComponent& component;
    FUnknownPtr<IAudioProcessor> processor;
    ParameterChanges changes;
    std::array<Parameter, maximum_parameters> parameters{};
    unsigned parameter_count{};
    std::unique_ptr<jack_client_t, decltype(&jack_client_close)> client{
        jack_client_open(client_name, static_cast<jack_options_t>(JackNoStartServer | JackUseExactName), nullptr), jack_client_close};
    std::array<jack_port_t*, stereo_channels> inputs{}, outputs{};
    jack_nframes_t frame_capacity{};
    bool jack_active{}, plugin_active{}, processing{};
};

bool read_bytes(char* bytes, std::size_t size, const std::atomic<bool>& online, bool allow_eof = false)
{
    std::size_t received = 0;
    while (received < size && online.load()) {
        pollfd input{STDIN_FILENO, POLLIN, 0};
        const auto ready = poll(&input, 1, command_poll_ms);
        if (ready == 0 || (ready < 0 && errno == EINTR)) continue;
        if (ready < 0) throw std::runtime_error("Could not poll VST3 worker input");
        const auto count = read(STDIN_FILENO, bytes + received, size - received);
        if (count < 0 && errno == EINTR) continue;
        if (count == 0 && received == 0 && allow_eof) return false;
        if (count <= 0) throw std::runtime_error("Truncated VST3 worker command");
        received += static_cast<std::size_t>(count);
    }
    return received == size;
}
}

int run_vst3_jack(IComponent& component, IEditController& controller)
{
    Worker worker(component, controller);
    worker.start();
    using namespace klangkern::vst3worker;
    Reply ready;
    ready.set_ready_client(client_name);
    vst3_wire::write(ready);
    std::uint32_t network_size;
    while (read_bytes(reinterpret_cast<char*>(&network_size), sizeof(network_size), worker.online, true)) {
        const auto size = ntohl(network_size);
        if (size == 0 || size > vst3_wire::protobuf_frame_limit)
            throw std::runtime_error("Invalid VST3 worker command size");
        std::string frame(size, '\0');
        if (!read_bytes(frame.data(), size, worker.online)) break;

        Command command;
        Reply reply;
        if (!command.ParseFromString(frame) || command.operation_case() == Command::OPERATION_NOT_SET)
            reply.set_error("Invalid VST3 worker command");
        else if (command.has_quit()) {
            reply.set_ok(true);
            vst3_wire::write(reply);
            break;
        } else {
            const auto& change = command.set_parameter();
            if (change.has_id() && change.has_normalized() && worker.set_parameter(change.id(), change.normalized()))
                reply.set_ok(true);
            else
                reply.set_error("Unknown parameter or invalid normalized value");
        }
        vst3_wire::write(reply);
    }
    return 0;
}
