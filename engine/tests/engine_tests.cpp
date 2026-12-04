#include "../dsp/dsp.hpp"
#include "../dsp/effects.hpp"
#include "../routing/effect_rack.hpp"
#include "../dsp/equalizer.hpp"
#include "../runtime/rack_history.hpp"
#include <cassert>
#include <memory>
#include <sstream>

void test_effect_rack()
{
    using namespace effect_rack;
    std::string unused;
    for (unsigned i = 2; i < count; ++i) unused += " 0 0 0 0";
    const std::string routes = " 10 10 17 0 0 0 0 0";
    std::istringstream settings("1 5 0 1 3 2 256 0 1 .5" + unused + routes);
    Rack rack;
    assert(rack.read(settings));
    assert(rack.slots[0].wet == fully_wet);
    assert(rack.slots[0].color_hue == 257 && rack.slots[2].color_hue == unset_hue);
    std::string wet, right, blank_hues;
    for (unsigned i = 0; i < count; ++i) {
        wet += " 1";
        right += " -1";
        if (i >= 2) blank_hues += " -1";
    }
    std::istringstream colored_settings("1 5 0 1 3 2 256 0 1 .5" + unused + routes
        + wet + right + " 0 300" + blank_hues);
    Rack colored_rack;
    assert(colored_rack.read(colored_settings));
    assert(colored_rack.slots[0].color_hue == 0 && colored_rack.slots[1].color_hue == 300);
    assert(rack.same_path(colored_rack, 0));
    std::istringstream mixed_settings("1 5 0 1 3 2 256 0 1 .5" + unused + routes
        + " 0 .25" + wet.substr(4));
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
        [&](unsigned slot, EffectSamples input) {
            const auto& effect = rack.slots[slot];
            return EffectSamples{internal_plugins::plugins[effect.kind].process(input[0], 1.f, effect.parameters), 0.f};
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
    assert(rack.slots[0].color_hue == unset_hue);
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

void test_expanded_rack()
{
    using namespace effect_rack;
    static_assert(left_source(7) == 16 && disconnected == 17 && right_source(7) == 25);
    static_assert(left_source(8) == 26 && right_source(10) == 31 && right_source(count - 1) == 137);
    Rack rack;
    unsigned source = 1;
    for (unsigned slot = 0; slot < count; ++slot) {
        rack.slots[slot] = {2, source_bit(source), 0, 1, 0, {.5f}};
        source = left_source(slot);
    }
    rack.routes[0] = source;
    assert(rack.valid());
    Plan plan;
    assert(rack.resolve(source, plan) && plan.size == count);
    const auto sample = render(rack, plan, source, [](unsigned) { return 1.f; },
        [](unsigned, EffectSamples input) { return EffectSamples{input[0] * .5f, 0.f}; });
    assert(sample == std::ldexp(1.f, -static_cast<int>(count)));
    assert(!rack.valid_source(right_source(count - 1)));
    rack.slots[0].sources = source_bit(source);
    assert(!rack.valid());
}

void test_stereo_routes()
{
    using namespace effect_rack;
    constexpr unsigned stereo_kind = 100;
    std::istringstream catalog("100 \"test-stereo\" \"Test Stereo\" \"Input\" 2 \"Output\" 2 0");
    internal_plugins::load_external(catalog);

    Rack rack;
    rack.slots[0] = {stereo_kind, source_bit(1)};
    rack.slots[1] = {2, source_bit(left_source(0)) | source_bit(right_source(0)), 0, 1, 0, {1.f}};
    rack.routes = {left_source(0), right_source(0), left_source(1), disconnected};
    assert(rack.valid());
    const auto render_route = [&](unsigned source) {
        Plan plan;
        assert(rack.resolve(source, plan));
        assert(plan.size == (source == left_source(1) ? 2 : 1));
        return render(rack, plan, source, [](unsigned input) { return input == 0 ? .25f : .5f; },
            [](unsigned slot, EffectSamples input) {
                return slot == 0 ? input : EffectSamples{input[0], 0.f};
            });
    };
    assert(render_route(rack.routes[0]) == .25f);
    assert(render_route(rack.routes[1]) == .25f); // Older racks mirror their input.
    const Rack mirrored = rack;
    rack.slots[0].right_sources = source_bit(2);
    assert(rack.valid() && !rack.same_path(mirrored, 1));
    assert(render_route(rack.routes[0]) == .25f);
    assert(render_route(rack.routes[1]) == .5f);
    assert(render_route(rack.routes[2]) == .75f);
    rack.slots[0].sources = 0;
    assert(rack.valid() && render_route(rack.routes[0]) == 0.f && render_route(rack.routes[1]) == .5f);
    rack.slots[0].sources = source_bit(1);
    assert(!rack.valid_source(right_source(1)));
    assert(!rack.valid_source(disconnected));
    rack.slots[0].right_sources = source_bit(right_source(0));
    assert(!rack.valid());
    rack.slots[0].right_sources = 0;
    rack.slots[0].sources = source_bit(left_source(1));
    assert(!rack.valid());
    rack.slots[0].sources = source_bit(1);
    rack.slots[1].right_sources = source_bit(2);
    assert(!rack.valid());
    internal_plugins::external_plugins.clear();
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

void test_rack_latency()
{
    using klangkern::RackHistory;
    using namespace effect_rack;
    RackHistory::Storage storage;
    for (const auto source : {1u, left_source(0), left_source(1)})
        storage[source - 1] = std::make_shared<RackHistory::Ring>(8);
    RackHistory instance;
    instance.use(storage);
    auto* history = &instance;
    RackHistory::Delays delays{};
    const RackHistory::Block live_input{.5f};
    const RackHistory::Inputs inputs{live_input.data()};
    const RackHistory::Gains gains{2.f};
    const unsigned first = left_source(0);
    const unsigned second = left_source(1);
    const auto junction = source_bit(1) | source_bit(first);
    delays[first - 1] = vst3::latency_blocks;
    const unsigned input_delay = RackHistory::input_delay(delays, junction);
    assert(input_delay == vst3::latency_blocks);
    delays[second - 1] = input_delay + vst3::latency_blocks;
    assert(history->tap(1, 0, inputs, gains).sample(0) == 1.f);
    assert(history->tap(1, 1, inputs, gains).sample(0) == 0.f);
    for (unsigned block = 0; block < 2 * vst3::latency_blocks + 2; ++block) {
        history->begin(1);
        history->write(1)[0] = block == 0 ? 1.f : 0.f;
        history->write(first)[0] = history->mix(delays, source_bit(1), delays[first - 1], inputs, gains).sample(0);
        assert(history->mix(delays, junction, input_delay, inputs, gains).sample(0) == (block == input_delay ? 2.f : 0.f));
        history->write(second)[0] = history->mix(delays, junction, delays[second - 1], inputs, gains).sample(0);
        assert(history->tap(second, 0, inputs, gains).sample(0) == (block == delays[second - 1] ? 2.f : 0.f));
    }
    history->invalidate(second);
    assert(!history->read(second, 0));
    history->begin(2);
    assert(!history->read(1, 1));
}

void test_sample_accurate_rack_latency()
{
    using klangkern::RackHistory;
    using namespace effect_rack;
    constexpr unsigned frames = 4;
    constexpr unsigned latency = 6;
    constexpr unsigned input = 1;
    constexpr unsigned effect = left_source(0);
    constexpr unsigned capacity = 24;
    RackHistory::Storage storage;
    for (const auto source : {input, effect})
        storage[source - 1] = std::make_shared<RackHistory::Ring>(capacity);
    RackHistory instance;
    instance.use(storage);
    auto* history = &instance;
    RackHistory::Delays delays{};
    delays[effect - 1] = latency;
    const auto sources = source_bit(input) | source_bit(effect);
    for (unsigned block = 0; block < capacity / frames + 2; ++block) {
        history->begin(frames);
        auto* dry = history->write(input);
        auto* wet = history->write(effect);
        const auto dry_tap = history->tap(input, latency, {}, {});
        for (unsigned i = 0; i < frames; ++i) {
            dry[i] = static_cast<float>(block * frames + i + 1);
            wet[i] = dry_tap.sample(i);
        }
        const auto mix = history->mix(delays, sources, latency, {}, {});
        for (unsigned i = 0; i < frames; ++i) {
            const int sample = static_cast<int>(block * frames + i) - latency;
            assert(mix.sample(i) == (sample < 0 ? 0.f : 2.f * (sample + 1)));
        }
    }
}

int main() {
    test_effect_rack();
    test_expanded_rack();
    test_rack_latency();
    test_sample_accurate_rack_latency();
    test_stereo_routes();
    assert(apply_saturation(.25f, 0.f) == .25f);
    assert(apply_saturation(.25f, 1.f) > .5f);
    assert(apply_saturation(-.25f, 1.f) == -apply_saturation(.25f, 1.f));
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
