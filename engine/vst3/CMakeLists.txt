cmake_minimum_required(VERSION 3.25)
project(klangkern_vst3 LANGUAGES CXX)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(KLANGKERN_VST3_SDK "" CACHE PATH "Path to the Steinberg VST3 SDK checkout")
if(NOT CMAKE_SYSTEM_NAME STREQUAL "Linux" OR NOT CMAKE_SYSTEM_PROCESSOR MATCHES "^(aarch64|arm64)$")
    message(FATAL_ERROR "The Klangkern VST3 probe targets native ARM64 Linux")
endif()
if(NOT EXISTS "${KLANGKERN_VST3_SDK}/public.sdk/source/vst/hosting/module_linux.cpp")
    message(FATAL_ERROR "Set KLANGKERN_VST3_SDK to a complete VST3 SDK checkout")
endif()

set(SMTG_ENABLE_VSTGUI_SUPPORT OFF CACHE BOOL "" FORCE)
set(SMTG_ENABLE_VST3_PLUGIN_EXAMPLES OFF CACHE BOOL "" FORCE)
set(SMTG_ENABLE_VST3_HOSTING_EXAMPLES OFF CACHE BOOL "" FORCE)
set(SMTG_RUN_VST_VALIDATOR OFF CACHE BOOL "" FORCE)
add_subdirectory("${KLANGKERN_VST3_SDK}" vst3-sdk EXCLUDE_FROM_ALL)

find_package(PkgConfig REQUIRED)
pkg_check_modules(JACK REQUIRED IMPORTED_TARGET jack)
add_executable(klangkern-vst3-probe probe.cpp jack_worker.cpp stream_worker.cpp
    "${KLANGKERN_VST3_SDK}/public.sdk/source/vst/hosting/module_linux.cpp"
    "${KLANGKERN_VST3_SDK}/public.sdk/source/vst/hosting/plugprovider.cpp")
target_link_libraries(klangkern-vst3-probe PRIVATE sdk_hosting PkgConfig::JACK ${CMAKE_DL_LIBS})
