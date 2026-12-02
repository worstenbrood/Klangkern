#include "editor_window.hpp"
#include "pluginterfaces/gui/iplugview.h"
#include "pluginterfaces/vst/ivsteditcontroller.h"

#include <X11/Xlib.h>
#include <fcntl.h>
#include <poll.h>
#include <unistd.h>

#include <algorithm>
#include <chrono>
#include <csignal>
#include <cmath>
#include <cstdio>
#include <cstdint>
#include <iostream>
#include <memory>
#include <stdexcept>
#include <string>
#include <vector>

namespace {
using namespace Steinberg;
using namespace Steinberg::Linux;
using Clock = std::chrono::steady_clock;
constexpr int maximum_width = 1920;
constexpr int maximum_height = 1200;
constexpr auto idle_wait = std::chrono::milliseconds(1000);
constexpr std::size_t handler_limit = 64;

bool usable(ViewRect rect)
{
    return rect.getWidth() > 0 && rect.getWidth() <= maximum_width
        && rect.getHeight() > 0 && rect.getHeight() <= maximum_height;
}

class EditorFrame final : public IPlugFrame, public IRunLoop, public Vst::IComponentHandler {
    struct EventHandler { IPtr<IEventHandler> handler; int fd; };
    struct Timer { IPtr<ITimerHandler> handler; std::chrono::milliseconds interval; Clock::time_point next; };
    std::vector<EventHandler> events;
    std::vector<Timer> timers;
    Display* display;
    Window window;
    Vst::IEditController& controller;
    std::string input;
    bool syncing{};

public:
    EditorFrame(Display* display, Window window, Vst::IEditController& controller)
        : display(display), window(window), controller(controller) {}

    tresult PLUGIN_API queryInterface(const TUID id, void** object) override
    {
        if (FUnknownPrivate::iidEqual(id, IRunLoop::iid))
            *object = static_cast<IRunLoop*>(this);
        else if (FUnknownPrivate::iidEqual(id, Vst::IComponentHandler::iid))
            *object = static_cast<Vst::IComponentHandler*>(this);
        else if (FUnknownPrivate::iidEqual(id, IPlugFrame::iid) || FUnknownPrivate::iidEqual(id, FUnknown::iid))
            *object = static_cast<IPlugFrame*>(this);
        else {
            *object = nullptr;
            return kNoInterface;
        }
        addRef();
        return kResultOk;
    }

    // The host keeps the frame alive until the view has detached and released it.
    uint32 PLUGIN_API addRef() override { return 1; }
    uint32 PLUGIN_API release() override { return 1; }

    tresult PLUGIN_API beginEdit(Vst::ParamID) override { return kResultOk; }
    tresult PLUGIN_API endEdit(Vst::ParamID) override { return kResultOk; }
    tresult PLUGIN_API restartComponent(int32) override { return kNotImplemented; }
    tresult PLUGIN_API performEdit(Vst::ParamID id, Vst::ParamValue value) override
    {
        if (syncing) return kResultOk;
        if (!std::isfinite(value) || value < 0 || value > 1) return kInvalidArgument;
        char line[64];
        const auto size = std::snprintf(line, sizeof(line), "%u %.9g\n", id, value);
        if (size <= 0 || static_cast<std::size_t>(size) >= sizeof(line)) return kResultFalse;
        return write(STDOUT_FILENO, line, size) == size ? kResultOk : kResultFalse;
    }

    void sync_parameters()
    {
        char chunk[1024];
        const auto bytes = read(STDIN_FILENO, chunk, sizeof(chunk));
        if (bytes <= 0) return;
        input.append(chunk, bytes);
        std::size_t end;
        while ((end = input.find('\n')) != std::string::npos) {
            unsigned id;
            double value;
            if (std::sscanf(input.c_str(), "%u %lf", &id, &value) == 2
                && std::isfinite(value) && value >= 0 && value <= 1) {
                syncing = true;
                controller.setParamNormalized(id, value);
                syncing = false;
            }
            input.erase(0, end + 1);
        }
        if (input.size() > sizeof(chunk)) input.clear();
    }

    tresult PLUGIN_API resizeView(IPlugView* view, ViewRect* size) override
    {
        if (!view || !size || !usable(*size)) return kInvalidArgument;
        XResizeWindow(display, window, size->getWidth(), size->getHeight());
        XFlush(display);
        return view->onSize(size);
    }

    tresult PLUGIN_API registerEventHandler(IEventHandler* handler, FileDescriptor fd) override
    {
        if (!handler || fd < 0 || events.size() >= handler_limit) return kInvalidArgument;
        events.push_back({handler, fd});
        return kResultOk;
    }

    tresult PLUGIN_API unregisterEventHandler(IEventHandler* handler) override
    {
        events.erase(std::remove_if(events.begin(), events.end(), [&](const auto& event) {
            return event.handler.get() == handler;
        }), events.end());
        return kResultOk;
    }

    tresult PLUGIN_API registerTimer(ITimerHandler* handler, TimerInterval milliseconds) override
    {
        if (!handler || !milliseconds || milliseconds > 60000 || timers.size() >= handler_limit)
            return kInvalidArgument;
        const std::chrono::milliseconds interval(milliseconds);
        timers.push_back({handler, interval, Clock::now() + interval});
        return kResultOk;
    }

    tresult PLUGIN_API unregisterTimer(ITimerHandler* handler) override
    {
        timers.erase(std::remove_if(timers.begin(), timers.end(), [&](const auto& timer) {
            return timer.handler.get() == handler;
        }), timers.end());
        return kResultOk;
    }

    void iterate()
    {
        // Callbacks may change the registrations. Hold references until the
        // notifications from this poll have been dispatched.
        auto registered = events;
        std::vector<pollfd> poll_fds{{ConnectionNumber(display), POLLIN, 0}, {STDIN_FILENO, POLLIN, 0}};
        for (const auto& event : registered) poll_fds.push_back({event.fd, POLLIN, 0});
        const auto now = Clock::now();
        auto wait = idle_wait;
        for (const auto& timer : timers)
            wait = std::min(wait, std::max(std::chrono::milliseconds(0),
                std::chrono::ceil<std::chrono::milliseconds>(timer.next - now)));
        const auto result = poll(poll_fds.data(), poll_fds.size(), static_cast<int>(wait.count()));
        if (result > 0) {
            if (poll_fds[1].revents & POLLIN) sync_parameters();
            for (std::size_t i = 0; i < registered.size(); ++i) {
                if (!(poll_fds[i + 2].revents & POLLIN)) continue;
                const auto& ready = registered[i];
                if (std::any_of(events.begin(), events.end(), [&](const auto& event) {
                    return event.handler.get() == ready.handler.get() && event.fd == ready.fd;
                })) ready.handler->onFDIsSet(ready.fd);
            }
        }
        std::vector<IPtr<ITimerHandler>> due;
        const auto tick = Clock::now();
        for (auto& timer : timers) {
            if (tick >= timer.next) {
                timer.next = tick + timer.interval;
                due.push_back(timer.handler);
            }
        }
        for (const auto& handler : due) {
            if (std::any_of(timers.begin(), timers.end(), [&](const auto& timer) {
                return timer.handler.get() == handler.get();
            })) handler->onTimer();
        }
    }
};
}

int run_vst3_editor(Steinberg::Vst::IEditController& controller)
{
    using namespace Steinberg;
    auto display = std::unique_ptr<Display, decltype(&XCloseDisplay)>(XOpenDisplay(nullptr), XCloseDisplay);
    if (!display) throw std::runtime_error("Could not open the isolated Xvfb display");
    auto view = owned(controller.createView(Vst::ViewType::kEditor));
    if (!view || view->isPlatformTypeSupported(kPlatformTypeX11EmbedWindowID) != kResultOk)
        throw std::runtime_error("This VST3 has no Linux X11 editor");
    ViewRect size{};
    if (view->getSize(&size) != kResultOk || !usable(size))
        throw std::runtime_error("Unsupported VST3 editor size");

    const Window window = XCreateSimpleWindow(display.get(), DefaultRootWindow(display.get()),
        0, 0, size.getWidth(), size.getHeight(), 0, 0, 0);
    XSelectInput(display.get(), window, StructureNotifyMask);
    XStoreName(display.get(), window, "Klangkern VST3 editor");
    XMapWindow(display.get(), window);
    XSync(display.get(), False);
    EditorFrame frame(display.get(), window, controller);
    view->setFrame(&frame);
    if (view->attached(reinterpret_cast<void*>(static_cast<std::uintptr_t>(window)),
            kPlatformTypeX11EmbedWindowID) != kResultOk) {
        view->setFrame(nullptr);
        throw std::runtime_error("VST3 editor refused its X11 parent");
    }
    XSync(display.get(), False);
    // XEmbed editors often paint a child window. Subscribe to that drawable
    // directly so its draws reliably generate damage notifications.
    Window root{}, parent{}, *children{};
    unsigned count{};
    Window drawable = window;
    if (XQueryTree(display.get(), window, &root, &parent, &children, &count) && count == 1) {
        XWindowAttributes child{};
        if (XGetWindowAttributes(display.get(), children[0], &child)
            && child.map_state == IsViewable
            && child.width == size.getWidth() && child.height == size.getHeight())
            drawable = children[0];
    }
    if (children) XFree(children);
    std::cout << drawable << std::endl;
    std::signal(SIGPIPE, SIG_IGN);
    fcntl(STDOUT_FILENO, F_SETFL, fcntl(STDOUT_FILENO, F_GETFL) | O_NONBLOCK);
    controller.setComponentHandler(&frame);
    bool running = true;
    while (running) {
        while (XPending(display.get())) {
            XEvent event{};
            XNextEvent(display.get(), &event);
            if (event.type == DestroyNotify && event.xdestroywindow.window == window) running = false;
        }
        if (running) frame.iterate();
    }
    view->removed();
    view->setFrame(nullptr);
    controller.setComponentHandler(nullptr);
    return 0;
}
