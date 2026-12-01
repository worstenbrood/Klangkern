#include "../dsp/dsp.hpp"
#include "../dsp/effects.hpp"
#include "../routing/effect_rack.hpp"
#include "../dsp/equalizer.hpp"
#include <cassert>
#include <sstream>

void test_effect_rack()
{
    using namespace effect_rack;
    const std::string unused = " 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0";
    const std::string routes = " 10 10 17 0 0 0 0 0";
    std::istringstream settings("1 5 0 1 3 2 256 0 1 .5" + unused + routes);
    Rack rack;
    assert(rack.read(settings));
    assert(rack.slots[0].wet == fully_wet);
    std::istringstream mixed_settings("1 5 0 1 3 2 256 0 1 .5" + unused + routes + " 0 .25 1 1 1 1 1 1");
    Rack mixed_rack;
    assert(mixed_rack.read(mixed_settings));
    assert(mixed_rack.slots[0].wet == 0.f && mixed_rack.slots[1].wet == .25f);
    mixed_rack.slots[0].wet = 1.1f;
    assert(!mixed_rack.valid());
    Plan plan;
    assert(rack.resolve(rack.routes[0], plan));
    assert(plan.inputs == (source_bit(1) | source_bit(3))
        && plan.size == 2 && plan.slots[0] == 0 && plan.slots[1] == 1);
    assert(rack.routes[1] == rack.routes[0] && rack.routes[2] == disconnected);
    const auto& saturation = internal_plugins::plugins[1];
    const auto& trim = internal_plugins::plugins[2];
    const float saturated = saturation.process(.25f, 1.f, {3.f});
    assert(trim.process(saturated, 1.f, {.5f}) == saturated * .5f);
    assert(trim.process(saturated, 0.f, {.5f}) == saturated);
    assert(trim.process(.25f, .5f, {.5f}) == .1875f);
    const float mixed = render(rack, plan, rack.routes[0],
        [](unsigned input) { return input == 0 ? .125f : .25f; },
        [&](unsigned slot, float sum) {
            const auto& effect = rack.slots[slot];
            return internal_plugins::plugins[effect.kind].process(sum, 1.f, effect.parameters);
        });
    assert(mixed == saturation.process(.375f, 1.f, {3.f}) * .5f);

    Rack next = rack;
    next.slots[0].bypass = 1;
    next.slots[0].wet = .25f;
    assert(rack.same_path(next, 0));
    next.slots[0].sources &= ~source_bit(1);
    assert(!rack.same_path(next, 0) && rack.same_path(next, 2));
    Exchange exchange;
    unsigned version = 0;
    const unsigned published = exchange.publish(next);
    exchange.read(rack, version);
    assert(version == published && rack.same_path(next, 0) && rack.slots[0].bypass && rack.slots[0].wet == .25f);

    std::istringstream cycle("1 517 0 1 3 2 256 0 1 .5" + unused + routes);
    assert(!next.read(cycle));
    std::istringstream missing("1 1024 0 1 3 2 256 0 1 .5" + unused + routes);
    assert(!next.read(missing));
    std::istringstream outside_range("1 5 0 1 3 2 256 0 1 2.1" + unused + routes);
    assert(!next.read(outside_range));
    std::istringstream wrong_count("1 5 0 0 2 256 0 1 .5" + unused + routes);
    assert(!next.read(wrong_count));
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
