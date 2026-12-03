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
find_package(Protobuf 3.15 REQUIRED)
set(WORKER_SCHEMA "${CMAKE_CURRENT_SOURCE_DIR}/../../protocol/vst3_worker.proto")
protobuf_generate_cpp(WORKER_SOURCES WORKER_HEADERS "${WORKER_SCHEMA}")
option(KLANGKERN_VST3_TEST_BINDINGS "Generate Python bindings for the VST3 test tools" OFF)
add_executable(klangkern-vst3-probe
    probe/main.cpp
    worker/jack_worker.cpp
    worker/stream_worker.cpp
    ${WORKER_SOURCES} ${WORKER_HEADERS}
    "${KLANGKERN_VST3_SDK}/public.sdk/source/vst/hosting/module_linux.cpp"
    "${KLANGKERN_VST3_SDK}/public.sdk/source/vst/hosting/plugprovider.cpp")
if(KLANGKERN_VST3_TEST_BINDINGS)
    add_custom_command(OUTPUT "${CMAKE_CURRENT_BINARY_DIR}/vst3_worker_pb2.py"
        COMMAND protobuf::protoc --proto_path "${CMAKE_CURRENT_SOURCE_DIR}/../../protocol"
            --python_out "${CMAKE_CURRENT_BINARY_DIR}" "${WORKER_SCHEMA}"
        DEPENDS "${WORKER_SCHEMA}" protobuf::protoc VERBATIM)
    add_custom_target(vst3_worker_python DEPENDS "${CMAKE_CURRENT_BINARY_DIR}/vst3_worker_pb2.py")
    add_dependencies(klangkern-vst3-probe vst3_worker_python)
endif()
target_include_directories(klangkern-vst3-probe PRIVATE "${CMAKE_CURRENT_BINARY_DIR}")
target_link_libraries(klangkern-vst3-probe PRIVATE sdk_hosting PkgConfig::JACK protobuf::libprotobuf ${CMAKE_DL_LIBS})

option(KLANGKERN_VST3_EDITOR "Build the isolated Linux X11 editor host" OFF)
if(KLANGKERN_VST3_EDITOR)
    pkg_check_modules(X11 REQUIRED IMPORTED_TARGET x11)
    target_sources(klangkern-vst3-probe PRIVATE worker/editor_window.cpp)
    target_compile_definitions(klangkern-vst3-probe PRIVATE KLANGKERN_VST3_EDITOR=1)
    target_link_libraries(klangkern-vst3-probe PRIVATE PkgConfig::X11)
endif()
