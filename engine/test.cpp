#include "dsp.hpp"
#include "effects.hpp"
#include "effect_rack.hpp"
#include "equalizer.hpp"
#include <cassert>
#include <sstream>

void test_effect_rack()
{
    using namespace effect_rack;
    const std::string unused = " 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0";
    const std::string routes = " 10 10 17 0 0 0 0 0";
    std::istringstream settings("1 3 0 3 2 9 0 2.5" + unused + routes);
    Rack rack;
    assert(rack.read(settings));
    Chain chain;
    assert(rack.resolve(rack.routes[0], chain));
    assert(chain.input == 3 && chain.size == 2 && chain.slots[0] == 1 && chain.slots[1] == 0);
    assert(rack.routes[1] == rack.routes[0] && rack.routes[2] == disconnected);
    const float saturated = apply(saturation, .25f, 1.f, 3.f);
    assert(apply(trim, saturated, 1.f, 2.5f) == saturated * .5f);
    assert(apply(trim, saturated, 0.f, 2.5f) == saturated);

    Rack next = rack;
    next.slots[0].bypass = 1;
    assert(rack.same_path(next, 0));
    next.slots[0].source = 4;
    assert(!rack.same_path(next, 0) && rack.same_path(next, 2));
    Exchange exchange;
    unsigned version = 0;
    const unsigned published = exchange.publish(next);
    exchange.read(rack, version);
    assert(version == published && rack.same_path(next, 0) && rack.slots[0].bypass);

    std::istringstream cycle("1 10 0 3 2 9 0 2.5" + unused + routes);
    assert(!next.read(cycle));
    std::istringstream missing("1 11 0 3 2 9 0 2.5" + unused + routes);
    assert(!next.read(missing));
}
float test_tone_energy(float frequency, ThreeBandEqualizer::Gains gains)
{
    constexpr unsigned sample_rate = 48000;
    constexpr unsigned frames = 4800;
    ThreeBandEqualizer eq;
    eq.configure(sample_rate);
    eq.begin_block(gains, frames, false);
    for (unsigned frame = 0; frame < frames; ++frame)
        eq.process(0.f);
    eq.end_block();

    eq.begin_block(gains, frames, false);
    float energy = 0;
    for (unsigned frame = 0; frame < frames; ++frame) {
        const float input = .25f * std::sin(6.28318530718f * frequency * frame / sample_rate);
        const float output = eq.process(input);
        energy += output * output;
    }
    return energy;
}

int main() {
    test_effect_rack();
    assert(apply_saturation(.25f, 1.f, 0.f) == .25f);
    assert(apply_saturation(.25f, 1.f, 1.f) > .5f);
    assert(apply_saturation(-.25f, 1.f, 1.f) == -apply_saturation(.25f, 1.f, 1.f));
    assert(process_sample(.5f, 2, false) == 1);
    assert(process_sample(-.5f, .5f, false) == -.25f);
    assert(process_sample(1, 2, true) == 0);
    assert(process_sample(0, 1, false) == 0);

    constexpr unsigned solo_channels = (1u << 0) | (1u << 7);
    assert(!channel_is_silent(false, 0, 1));
    assert(channel_is_silent(true, 0, 1));
    assert(!channel_is_silent(false, solo_channels, 0));
    assert(!channel_is_silent(false, solo_channels, 7));
    assert(channel_is_silent(false, solo_channels, 1));
    assert(channel_is_silent(true, solo_channels, 0));

    ThreeBandEqualizer flat;
    flat.configure(48000);
    flat.begin_block({1.f, 1.f, 1.f}, 2, false);
    assert(flat.process(.25f) == .25f);
    assert(flat.process(-.125f) == -.125f);
    assert(test_tone_energy(60, {2.f, 1.f, 1.f}) > 2 * test_tone_energy(60, {1.f, 1.f, 1.f}));
    assert(test_tone_energy(800, {1.f, 2.f, 1.f}) > 2 * test_tone_energy(800, {1.f, 1.f, 1.f}));
    assert(test_tone_energy(8500, {1.f, 1.f, 2.f}) > 2 * test_tone_energy(8500, {1.f, 1.f, 1.f}));
}
