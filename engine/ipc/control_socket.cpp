#include "control_socket.hpp"
#include "protobuf_frame.hpp"

#include <arpa/inet.h>
#include <poll.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <unistd.h>

#include <cstdio>
#include <cstring>
#include <cerrno>
#include <chrono>
#include <cstdint>

namespace {
using klangkern::ipc::protobuf_frame_limit;
constexpr int control_backlog = 8;
constexpr int control_poll_interval_ms = 20;
constexpr auto control_peer_timeout = std::chrono::seconds(1);
constexpr mode_t control_socket_umask = S_IRWXG | S_IRWXO;

using Clock = std::chrono::steady_clock;

template<class Transfer>
bool transfer_frame(int peer, short event, Clock::time_point deadline, char* data, std::size_t size, Transfer transfer)
{
    while (size) {
        const auto remaining = std::chrono::ceil<std::chrono::milliseconds>(deadline - Clock::now());
        if (remaining.count() <= 0) return false;
        const auto count = transfer(data, size);
        if (count < 0 && errno == EINTR) continue;
        if (count < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) {
            pollfd io{peer, event, 0};
            const int ready = poll(&io, 1, static_cast<int>(remaining.count()));
            if (ready > 0 || (ready < 0 && errno == EINTR)) continue;
            return false;
        }
        if (count <= 0) return false;
        data += count;
        size -= static_cast<std::size_t>(count);
    }
    return true;
}

void handle_peer(int peer, const ControlCommand& handle_command)
{
    using namespace klangkern::control;
    const auto deadline = Clock::now() + control_peer_timeout;
    auto receive = [&](char* data, std::size_t length) {
        return transfer_frame(peer, POLLIN, deadline, data, length,
            [peer](char* bytes, std::size_t size) { return recv(peer, bytes, size, MSG_DONTWAIT); });
    };
    auto transmit = [&](char* data, std::size_t length) {
        return transfer_frame(peer, POLLOUT, deadline, data, length,
            [peer](const char* bytes, std::size_t size) { return send(peer, bytes, size, MSG_DONTWAIT | MSG_NOSIGNAL); });
    };
    std::uint32_t network_size;
    if (!receive(reinterpret_cast<char*>(&network_size), sizeof(network_size))) return;
    const auto size = ntohl(network_size);
    if (size == 0 || size > protobuf_frame_limit) return;
    std::string frame(size, '\0');
    if (!receive(frame.data(), size)) return;
    Request request;
    Reply reply;
    if (request.ParseFromArray(frame.data(), static_cast<int>(size)))
        reply = handle_command(request);
    else
        reply.set_error(ERROR_INVALID_REQUEST);
    if (!reply.SerializeToString(&frame) || frame.empty() || frame.size() > protobuf_frame_limit) return;
    network_size = htonl(static_cast<std::uint32_t>(frame.size()));
    if (transmit(reinterpret_cast<char*>(&network_size), sizeof(network_size)))
        transmit(frame.data(), frame.size());
}
}

int run_control_socket(const char* path, const std::atomic<bool>& running,
    const ControlCommand& handle_command, const std::function<void()>& maintain)
{
    sockaddr_un address{};
    if (std::strlen(path) >= sizeof(address.sun_path)) {
        std::fprintf(stderr, "Control socket path is too long\n");
        return 1;
    }
    const int listener = socket(AF_UNIX, SOCK_STREAM, 0);
    address.sun_family = AF_UNIX;
    std::strcpy(address.sun_path, path);
    umask(control_socket_umask);
    unlink(path);

    if (listener < 0 || bind(listener, reinterpret_cast<sockaddr*>(&address), sizeof(address))
        || listen(listener, control_backlog)) {
        std::perror("socket");
        if (listener >= 0)
            close(listener);
        return 1;
    }

    while (running.load(std::memory_order_relaxed)) {
        maintain();
        pollfd poll_listener{listener, POLLIN, 0};
        if (poll(&poll_listener, 1, control_poll_interval_ms) <= 0)
            continue;

        const int peer = accept(listener, nullptr, nullptr);
        if (peer < 0)
            continue;

        handle_peer(peer, handle_command);
        close(peer);
    }

    close(listener);
    unlink(path);
    return 0;
}
