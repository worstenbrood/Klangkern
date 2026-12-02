#include "runtime/engine.hpp"

#include <csignal>
#include <cstring>
#include <sys/un.h>

namespace {
constexpr int socket_argument = 1;
static_assert(std::atomic<bool>::is_always_lock_free);
std::atomic<bool> running{true};

void stop(int)
{
    running.store(false, std::memory_order_relaxed);
}
}

int main(int argc, char** argv)
{
    if (argc != socket_argument + 1 || std::strlen(argv[socket_argument]) >= sizeof(sockaddr_un::sun_path))
        return 2;

    std::signal(SIGINT, stop);
    std::signal(SIGTERM, stop);
    std::signal(SIGPIPE, SIG_IGN);

    klangkern::Engine engine(running);
    return engine.run(argv[socket_argument]);
}
