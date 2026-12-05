#include <jack/jack.h>
#include <atomic>
#include <cmath>
#include <csignal>
#include <cstdio>
#include <unistd.h>

namespace {
constexpr float amplitude = .08f;
constexpr unsigned cycle_frames = 128;
constexpr unsigned minimum_warmup_blocks = 30;
constexpr double minimum_power = .00001;
struct Signal {
    jack_port_t *source{}, *sink{};
    float cycle[cycle_frames]{};
    unsigned position{}, warmup{};
    unsigned monitored{}, gaps{};
};
volatile std::sig_atomic_t running = 1;
void stop(int) { running = 0; }
int tick(jack_nframes_t frames, void* context) {
    auto& signal = *static_cast<Signal*>(context);
    auto* out = static_cast<float*>(jack_port_get_buffer(signal.source, frames));
    const auto* in = static_cast<const float*>(jack_port_get_buffer(signal.sink, frames));
    double power = 0;
    for (unsigned i = 0; i < frames; ++i) {
        out[i] = signal.cycle[signal.position++ % cycle_frames];
        power += in[i] * in[i];
    }
    if (signal.warmup < minimum_warmup_blocks) {
        signal.warmup = power / frames > minimum_power ? signal.warmup + 1 : 0;
    } else {
        ++signal.monitored;
        if (!(power / frames > minimum_power)) ++signal.gaps;
    }
    return 0;
}
}

int main() {
    auto* client = jack_client_open("rescan-test", JackNoStartServer, nullptr);
    if (!client) return 1;
    Signal signal;
    for (unsigned i = 0; i < cycle_frames; ++i)
        signal.cycle[i] = amplitude * std::sin(2 * std::acos(-1.0) * i / cycle_frames);
    signal.source = jack_port_register(client, "source", JACK_DEFAULT_AUDIO_TYPE, JackPortIsOutput, 0);
    signal.sink = jack_port_register(client, "sink", JACK_DEFAULT_AUDIO_TYPE, JackPortIsInput, 0);
    if (!signal.source || !signal.sink || jack_set_process_callback(client, tick, &signal)
        || jack_activate(client)
        || jack_connect(client, "rescan-test:source", "klangkern:in_1")
        || jack_connect(client, "klangkern:out_1", "rescan-test:sink"))
        return 2;
    std::signal(SIGTERM, stop);
    std::puts("ready");
    std::fflush(stdout);
    while (running) usleep(10000);
    jack_client_close(client);
    std::printf("%u %u\n", signal.monitored, signal.gaps);
}
