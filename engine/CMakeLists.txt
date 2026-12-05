cmake_minimum_required(VERSION 3.16)
project(klangkern LANGUAGES CXX)
set(CMAKE_CXX_STANDARD 17)
find_package(PkgConfig REQUIRED)
pkg_check_modules(JACK REQUIRED IMPORTED_TARGET jack)
find_package(Threads REQUIRED)
find_package(Protobuf 3.15 REQUIRED)
protobuf_generate_cpp(CONTROL_SOURCES CONTROL_HEADERS ../protocol/control.proto)
add_executable(klangkern
    main.cpp
    runtime/engine.cpp
    runtime/rack_resources.cpp
    runtime/audio_callback.cpp
    routing/engine_ports.cpp
    ipc/control_socket.cpp
    ipc/engine_control.cpp
    ipc/engine_status.cpp
    ipc/vst3_catalog.cpp
    vst3/host/rack_bridge.cpp
    ${CONTROL_SOURCES} ${CONTROL_HEADERS})
target_include_directories(klangkern PRIVATE "${CMAKE_CURRENT_BINARY_DIR}")
target_link_libraries(klangkern PRIVATE PkgConfig::JACK Threads::Threads protobuf::libprotobuf)
