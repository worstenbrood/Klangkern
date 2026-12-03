cmake_minimum_required(VERSION 3.25)
project(klangkern_windows_vst3 LANGUAGES CXX)
if(NOT WIN32 OR NOT MINGW OR NOT CMAKE_SIZEOF_VOID_P EQUAL 8)
    message(FATAL_ERROR "The experimental worker requires a 64-bit Windows MinGW toolchain")
endif()

set(KLANGKERN_VST3_SDK "" CACHE PATH "VST3 SDK checkout")
set(KLANGKERN_WINDOWS_PROTOBUF "" CACHE PATH "Static Protobuf cross installation")
set(KLANGKERN_GENERATED_PROTOBUF "" CACHE PATH "Directory containing generated worker bindings")
find_library(WINDOWS_PROTOBUF_LIBRARY NAMES protobuf
    PATHS "${KLANGKERN_WINDOWS_PROTOBUF}/lib" NO_DEFAULT_PATH REQUIRED)

set(SDK "${KLANGKERN_VST3_SDK}")
set(HOST "${SDK}/public.sdk/source/vst/hosting")
set(API "${SDK}/pluginterfaces/base")
add_executable(klangkern-vst3-windows
    ../probe/main.cpp
    ../worker/stream_worker.cpp
    ../worker/editor_window_win32.cpp
    "${SDK}/public.sdk/source/common/commoniids.cpp"
    "${SDK}/public.sdk/source/common/commonstringconvert.cpp"
    "${SDK}/public.sdk/source/common/threadchecker_win32.cpp"
    "${HOST}/connectionproxy.cpp"
    "${HOST}/hostclasses.cpp"
    "${HOST}/module.cpp"
    "${HOST}/module_win32.cpp"
    "${HOST}/parameterchanges.cpp"
    "${HOST}/pluginterfacesupport.cpp"
    "${HOST}/plugprovider.cpp"
    "${SDK}/public.sdk/source/vst/utility/stringconvert.cpp"
    "${SDK}/public.sdk/source/vst/vstinitiids.cpp"
    "${API}/coreiids.cpp"
    "${API}/funknown.cpp"
    "${API}/ustring.cpp"
    "${KLANGKERN_GENERATED_PROTOBUF}/vst3_worker.pb.cc")
target_compile_features(klangkern-vst3-windows PRIVATE cxx_std_17)
target_compile_definitions(klangkern-vst3-windows PRIVATE RELEASE=1 NOMINMAX KLANGKERN_VST3_EDITOR=1)
target_include_directories(klangkern-vst3-windows PRIVATE "${SDK}"
    "${KLANGKERN_WINDOWS_PROTOBUF}/include" "${KLANGKERN_GENERATED_PROTOBUF}")
target_link_options(klangkern-vst3-windows PRIVATE -static)
target_link_libraries(klangkern-vst3-windows PRIVATE "${WINDOWS_PROTOBUF_LIBRARY}" ole32 shell32 user32 uuid)
