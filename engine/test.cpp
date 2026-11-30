#include "dsp.hpp"
#include "effects.hpp"
#include "equalizer.hpp"
#include <cassert>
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
