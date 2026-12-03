#include "rack_bridge.hpp"

#include <cerrno>
#include <fcntl.h>
#include <poll.h>
#include <stdexcept>
#include <unistd.h>

namespace vst3 {
namespace {
constexpr int poll_ms = 10;
constexpr auto startup_timeout = std::chrono::seconds(5);
constexpr auto block_timeout = std::chrono::milliseconds(250);
constexpr auto active_interval = std::chrono::microseconds(250);
constexpr auto idle_interval = std::chrono::microseconds(5000);

void make_nonblocking(int fd)
{
    const int flags = fcntl(fd, F_GETFL);
    if (flags == -1 || fcntl(fd, F_SETFL, flags | O_NONBLOCK) == -1)
        throw std::runtime_error("Invalid VST3 worker pipe");
}
}

RackBridge::RackBridge(int to, int from) : to_worker(to), from_worker(from)
{
    make_nonblocking(to_worker);
    make_nonblocking(from_worker);
    transport = std::thread([this] { run(); });
}

RackBridge::~RackBridge()
{
    running.store(false);
    transport.join();
    close(to_worker);
    close(from_worker);
}

bool RackBridge::transfer(int fd, void* data, std::size_t length, bool sending,
    std::chrono::steady_clock::time_point deadline)
{
    auto* bytes = static_cast<unsigned char*>(data);
    while (length && running.load() && std::chrono::steady_clock::now() < deadline) {
        const auto count = sending ? write(fd, bytes, length) : read(fd, bytes, length);
        if (count > 0) {
            bytes += count;
            length -= count;
        } else if (count == 0 || (errno != EAGAIN && errno != EWOULDBLOCK && errno != EINTR)) {
            return false;
        } else {
            pollfd descriptor{fd, static_cast<short>(sending ? POLLOUT : POLLIN), 0};
            poll(&descriptor, 1, poll_ms);
        }
    }
    return length == 0;
}

void RackBridge::run()
{
    using Clock = std::chrono::steady_clock;
    std::uint32_t handshake{};
    if (!transfer(from_worker, &handshake, sizeof(handshake), false, Clock::now() + startup_timeout)
        || (handshake != ready && handshake != deferred_ready && handshake != ready_with_latency))
        return;
    const bool deferred = handshake == deferred_ready;
    bool assigned_to_rack = false;
    online.store(true, std::memory_order_release);
    AudioBlock discarded;
    while (running.load()) {
        bool carries_latency = handshake == ready_with_latency;
        if (deferred) {
            const bool wanted = assigned.load(std::memory_order_relaxed);
            if (wanted != assigned_to_rack) {
                Request control{};
                control.frames = wanted ? activate_worker : deactivate_worker;
                if (!transfer(to_worker, &control, sizeof(control), true, Clock::now() + block_timeout))
                    break;
                assigned_to_rack = wanted;
                failed.store(false, std::memory_order_relaxed);
            }
        }
        const auto* input = requests.readable();
        if (!input) {
            pollfd worker{from_worker, POLLIN, 0};
            if (poll(&worker, 1, 0) > 0) break;
            std::this_thread::sleep_for(active_route.load(std::memory_order_relaxed) ? active_interval : idle_interval);
            continue;
        }
        auto* output = responses.writable();
        auto* destination = output ? output : &discarded;
        auto request = input->request;
        const auto bytes = request.frames * sizeof(float);
        const auto deadline = Clock::now() + block_timeout;
        if (!transfer(to_worker, &request, sizeof(request), true, deadline)
            || !transfer(to_worker, const_cast<float*>(input->samples.data()), bytes, true, deadline)
            || !transfer(to_worker, const_cast<float*>(input->right_samples.data()), bytes, true, deadline))
            break;
        if (deferred) {
            std::uint32_t result{};
            if (!transfer(from_worker, &result, sizeof(result), false, deadline)
                || (result != pending_block && result != processed_block
                    && result != processed_block_with_latency && result != failed_block))
                break;
            failed.store(result == failed_block, std::memory_order_relaxed);
            carries_latency = result == processed_block_with_latency;
            if (result != processed_block && !carries_latency) {
                requests.release();
                continue;
            }
        }
        std::uint32_t reported{};
        if (carries_latency
            && (!transfer(from_worker, &reported, sizeof(reported), false, deadline)
                || reported > maximum_plugin_latency))
            break;
        if (!transfer(from_worker, destination->samples.data(), bytes, false, deadline)
            || !transfer(from_worker, destination->right_samples.data(), bytes, false, deadline))
            break;
        destination->sequence = input->sequence;
        destination->latency = reported;
        destination->request = request;
        requests.release();
        latency.store(reported, std::memory_order_relaxed);
        if (output) responses.publish();
    }
    online.store(false, std::memory_order_release);
}
}
