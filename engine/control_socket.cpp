#include "control_socket.hpp"

#include <poll.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <unistd.h>

#include <cstdio>
#include <cstring>

namespace {
constexpr std::size_t command_limit = 1024;
constexpr int control_backlog = 8;
constexpr int control_poll_interval_ms = 200;
constexpr timeval control_peer_timeout{1, 0};
constexpr mode_t control_socket_umask = S_IRWXG | S_IRWXO;
}

int run_control_socket(const char* path, const volatile std::sig_atomic_t& running, const ControlCommand& handle_command)
{
    const int listener = socket(AF_UNIX, SOCK_STREAM, 0);
    sockaddr_un address{};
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

    while (running) {
        pollfd poll_listener{listener, POLLIN, 0};
        if (poll(&poll_listener, 1, control_poll_interval_ms) <= 0)
            continue;

        const int peer = accept(listener, nullptr, nullptr);
        if (peer < 0)
            continue;

        setsockopt(peer, SOL_SOCKET, SO_RCVTIMEO, &control_peer_timeout, sizeof(control_peer_timeout));
        setsockopt(peer, SOL_SOCKET, SO_SNDTIMEO, &control_peer_timeout, sizeof(control_peer_timeout));

        std::string line;
        char character;
        while (line.size() < command_limit && read(peer, &character, 1) == 1 && character != '\n')
            line += character;

        const auto response = handle_command(line) + "\n";
        std::size_t sent = 0;
        while (sent < response.size()) {
            const auto written = send(peer, response.data() + sent, response.size() - sent, MSG_NOSIGNAL);
            if (written <= 0)
                break;
            sent += static_cast<std::size_t>(written);
        }
        close(peer);
    }

    close(listener);
    unlink(path);
    return 0;
}
