#include "dsp.hpp"
#include <cassert>
int main() {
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
}
