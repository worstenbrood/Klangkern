#pragma once

#include <array>
#include <cstdint>

namespace effect_rack {
constexpr unsigned channel_count = 8;
constexpr unsigned legacy_count = 8;
constexpr unsigned count = 64;
constexpr unsigned disconnected = channel_count + legacy_count + 1;
constexpr unsigned legacy_last_source = disconnected + legacy_count;
constexpr unsigned last_source = legacy_last_source + 2 * (count - legacy_count);
constexpr unsigned legacy_mask_width = 31;
constexpr unsigned legacy_source_mask = ((1u << legacy_mask_width) - 1) & ~(1u << (disconnected - 1));

// Keep source IDs for the original slots; higher IDs are appended as stereo pairs.
constexpr unsigned left_source(unsigned slot) noexcept {
    return slot < legacy_count ? channel_count + slot + 1
        : legacy_last_source + 2 * (slot - legacy_count) + 1;
}
constexpr unsigned right_source(unsigned slot) noexcept {
    return slot < legacy_count ? disconnected + slot + 1 : left_source(slot) + 1;
}
constexpr unsigned source_slot(unsigned source) noexcept {
    if (source < disconnected) return source - channel_count - 1;
    if (source <= legacy_last_source) return source - disconnected - 1;
    return (source - legacy_last_source - 1) / 2 + legacy_count;
}
constexpr bool is_source(unsigned source) noexcept {
    return source != 0 && source <= last_source && source != disconnected;
}

class Sources {
public:
    static constexpr unsigned word_width = 64;
    static constexpr unsigned word_count = (last_source + word_width - 1) / word_width;
    std::array<std::uint64_t, word_count> words{};

    constexpr Sources(std::uint64_t low = 0) noexcept : words{low} {}
    constexpr unsigned legacy_mask() const noexcept { return words[0] & legacy_source_mask; }
    constexpr bool has(unsigned source) const noexcept {
        return is_source(source)
            && (words[(source - 1) / word_width] & (std::uint64_t{1} << ((source - 1) % word_width)));
    }
    constexpr void add(unsigned source) noexcept {
        if (is_source(source))
            words[(source - 1) / word_width] |= std::uint64_t{1} << ((source - 1) % word_width);
    }
    explicit constexpr operator bool() const noexcept {
        for (auto word : words) if (word) return true;
        return false;
    }
    unsigned take_first() noexcept {
        for (unsigned index = 0; index < word_count; ++index) {
            auto& word = words[index];
            if (!word) continue;
            const auto source = index * word_width + __builtin_ctzll(word) + 1;
            word &= word - 1;
            return source;
        }
        return 0;
    }
    Sources& operator|=(const Sources& other) noexcept {
        for (unsigned index = 0; index < word_count; ++index) words[index] |= other.words[index];
        return *this;
    }
    friend Sources operator|(Sources left, const Sources& right) noexcept {
        return left |= right;
    }
    friend Sources operator&(Sources left, const Sources& right) noexcept {
        for (unsigned index = 0; index < word_count; ++index) left.words[index] &= right.words[index];
        return left;
    }
    friend Sources operator~(Sources sources) noexcept {
        for (auto& word : sources.words) word = ~word;
        return sources;
    }
    Sources& operator&=(const Sources& other) noexcept { return *this = *this & other; }
    friend bool operator==(const Sources& left, const Sources& right) noexcept {
        return left.words == right.words;
    }
    friend bool operator!=(const Sources& left, const Sources& right) noexcept { return !(left == right); }
};

inline constexpr Sources source_bit(unsigned source) noexcept {
    Sources result;
    result.add(source);
    return result;
}

using SlotMask = std::uint64_t;
constexpr SlotMask slot_bit(unsigned slot) noexcept { return SlotMask{1} << slot; }
static_assert(count <= Sources::word_width);
}
