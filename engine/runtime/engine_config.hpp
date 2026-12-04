#pragma once

#include "../routing/effect_rack.hpp"
#include <array>
#include <chrono>
#include <cstddef>

namespace klangkern::engine_config {
inline constexpr unsigned channel_count = effect_rack::channel_count;
inline constexpr unsigned first_channel = 1;
inline constexpr unsigned disconnected_source = 0;
inline constexpr auto patch_fade_timeout = std::chrono::milliseconds(350);
inline constexpr auto patch_fade_poll_interval = std::chrono::milliseconds(1);
inline constexpr float minimum_gain = 0.f;
inline constexpr float maximum_gain = 2.f;
inline constexpr float minimum_volume = 0.f;
inline constexpr float maximum_volume = 1.4125375446f; // 10^(3 dB / 20)
inline constexpr float unity_gain = 1.f;
inline constexpr float unity_volume = 1.f;
inline constexpr float minimum_eq_db = -12.f;
inline constexpr float maximum_eq_db = 12.f;
inline constexpr float amplitude_db_scale = 20.f;
inline constexpr std::size_t maximum_hardware_port_bytes = 512;
inline constexpr auto jack_client_name = "klangkern";
inline constexpr auto physical_output_setting = "/.klangkern/connect-physical-outputs";

inline constexpr float decibel_base = 10.f;
inline constexpr unsigned ascii_control_limit = 32;
inline constexpr unsigned ascii_delete = 127;
inline constexpr std::array supported_pcm_bits{16u, 24u, 32u};

inline constexpr auto input_port_prefix = "in_";
inline constexpr auto output_port_prefix = "out_";

inline constexpr auto home_env = "HOME";
inline constexpr auto device_profile_env = "KLANGKERN_DEVICE_PROFILE";
inline constexpr auto capture_bits_env = "KLANGKERN_CAPTURE_BITS";
inline constexpr auto playback_bits_env = "KLANGKERN_PLAYBACK_BITS";
inline constexpr auto port_profile_env = "KLANGKERN_PORT_PROFILE";
inline constexpr auto mixer_patch_env = "KLANGKERN_MIXER_PATCH";
inline constexpr auto vst3_catalog_env = "KLANGKERN_VST3_CATALOG";
inline constexpr auto vst3_workers_env = "KLANGKERN_VST3_WORKERS";
inline constexpr auto vst3_worker_socket_env = "KLANGKERN_VST3_WORKER_SOCKET";
inline constexpr unsigned vst3_instances_per_class = 8; // Worker broker capacity.
inline constexpr auto effect_rack_env = "KLANGKERN_EFFECT_RACK_PLUGINS";
}
