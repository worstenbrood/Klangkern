#define WIN32_LEAN_AND_MEAN
#include <windows.h>

#include "editor_window.hpp"
#include "pluginterfaces/gui/iplugview.h"
#include "pluginterfaces/vst/ivsteditcontroller.h"

#include <cmath>
#include <cstdio>
#include <iostream>
#include <memory>
#include <stdexcept>
#include <string>
#include <string_view>

namespace {
using namespace Steinberg;
using namespace Steinberg::Vst;
constexpr wchar_t window_class[] = L"KlangkernVst3Host";
constexpr wchar_t window_title[] = L"Klangkern Windows VST3 editor";
constexpr int maximum_width = 1920;
constexpr int maximum_height = 1200;
constexpr DWORD input_buffer_size = 1024;
constexpr DWORD shutdown_wait_ms = 25;
constexpr UINT parameter_input = WM_APP + 1;

struct CloseWinHandle {
    void operator()(HANDLE handle) const noexcept { CloseHandle(handle); }
};
using WinHandle = std::unique_ptr<void, CloseWinHandle>;

WinHandle event()
{
    WinHandle handle(CreateEventW(nullptr, FALSE, FALSE, nullptr));
    if (!handle) throw std::runtime_error("Could not create an editor I/O event");
    return handle;
}

class ParameterPipe {
public:
    bool start()
    {
        const auto input = GetStdHandle(STD_INPUT_HANDLE);
        if (!input || input == INVALID_HANDLE_VALUE)
            return false;
        // Ensure the GUI thread has a message queue before the pipe thread posts to it.
        MSG message{};
        PeekMessageW(&message, nullptr, 0, 0, PM_NOREMOVE);
        gui_thread = GetCurrentThreadId();
        pipe = input;
        reader.reset(CreateThread(nullptr, 0, &ParameterPipe::read, this, 0, nullptr));
        return static_cast<bool>(reader);
    }

    ~ParameterPipe()
    {
        if (!reader) return;
        SetEvent(stop.get());
        // A read may begin just after shutdown first tries to cancel it.
        while (WaitForSingleObject(reader.get(), shutdown_wait_ms) == WAIT_TIMEOUT) {
            CancelSynchronousIo(reader.get());
        }
    }

    std::string_view payload() const noexcept { return {buffer, length}; }
    void release() noexcept { SetEvent(consumed.get()); }

private:
    static DWORD WINAPI read(void* context)
    {
        return static_cast<ParameterPipe*>(context)->read_chunks();
    }

    DWORD read_chunks()
    {
        const HANDLE controls[]{stop.get(), consumed.get()};
        while (WaitForSingleObject(stop.get(), 0) == WAIT_TIMEOUT) {
            if (!ReadFile(pipe, buffer, sizeof(buffer), &length, nullptr) || !length)
                return 0;
            if (!PostThreadMessageW(gui_thread, parameter_input, 0, 0))
                break;
            if (WaitForMultipleObjects(2, controls, FALSE, INFINITE) != WAIT_OBJECT_0 + 1)
                break;
        }
        return 0;
    }

    DWORD gui_thread{};
    HANDLE pipe{};
    WinHandle consumed = event(), stop = event(), reader;
    char buffer[input_buffer_size];
    DWORD length{};
};

ParameterPipe* host_parameters{};

bool valid(const ViewRect& rect)
{
    return rect.getWidth() > 0 && rect.getWidth() <= maximum_width
        && rect.getHeight() > 0 && rect.getHeight() <= maximum_height;
}

void resize(HWND window, const ViewRect& rect)
{
    RECT bounds{0, 0, rect.getWidth(), rect.getHeight()};
    AdjustWindowRect(&bounds, WS_OVERLAPPEDWINDOW, FALSE);
    SetWindowPos(window, nullptr, 0, 0, bounds.right - bounds.left, bounds.bottom - bounds.top,
        SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
}

class Frame final : public IPlugFrame, public IComponentHandler {
public:
    Frame(HWND window, IEditController& controller) : window(window), controller(controller) {}

    tresult PLUGIN_API queryInterface(const TUID id, void** object) override
    {
        if (FUnknownPrivate::iidEqual(id, IComponentHandler::iid))
            *object = static_cast<IComponentHandler*>(this);
        else if (FUnknownPrivate::iidEqual(id, IPlugFrame::iid) || FUnknownPrivate::iidEqual(id, FUnknown::iid))
            *object = static_cast<IPlugFrame*>(this);
        else {
            *object = nullptr;
            return kNoInterface;
        }
        addRef();
        return kResultOk;
    }

    uint32 PLUGIN_API addRef() override { return 1; }
    uint32 PLUGIN_API release() override { return 1; }
    tresult PLUGIN_API beginEdit(ParamID) override { return kResultOk; }
    tresult PLUGIN_API endEdit(ParamID) override { return kResultOk; }
    tresult PLUGIN_API restartComponent(int32) override { return kNotImplemented; }
    tresult PLUGIN_API performEdit(ParamID id, ParamValue value) override
    {
        if (syncing) return kResultOk;
        if (!std::isfinite(value) || value < 0 || value > 1) return kInvalidArgument;
        return std::printf("%u %.9g\n", id, value) > 0 && std::fflush(stdout) == 0 ? kResultOk : kResultFalse;
    }

    tresult PLUGIN_API resizeView(IPlugView* view, ViewRect* size) override
    {
        if (!view || !size || !valid(*size)) return kInvalidArgument;
        resize(window, *size);
        return view->onSize(size);
    }

    bool sync_parameters(std::string_view chunk)
    {
        input.append(chunk);
        for (auto end = input.find('\n'); end != std::string::npos; end = input.find('\n')) {
            if (input.compare(0, end, "CLOSE") == 0)
                return false;
            if (input.compare(0, end, "SHOW") == 0)
                ShowWindow(window, SW_SHOWNOACTIVATE);
            if (input.compare(0, end, "HIDE") == 0)
                ShowWindow(window, SW_HIDE);
            unsigned id;
            double value;
            if (std::sscanf(input.substr(0, end).c_str(), "%u %lf", &id, &value) == 2
                && std::isfinite(value) && value >= 0 && value <= 1) {
                syncing = true;
                controller.setParamNormalized(id, value);
                syncing = false;
            }
            input.erase(0, end + 1);
        }
        if (input.size() > input_buffer_size) input.clear();
        return true;
    }

private:
    HWND window;
    IEditController& controller;
    std::string input;
    bool syncing{};
};

LRESULT CALLBACK window_proc(HWND window, UINT message, WPARAM wparam, LPARAM lparam)
{
    if (message == WM_CLOSE) {
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(window, message, wparam, lparam);
}
}

int run_vst3_editor(IEditController& controller)
{
    const auto view = owned(controller.createView(ViewType::kEditor));
    ViewRect bounds;
    if (!view || view->isPlatformTypeSupported(kPlatformTypeHWND) != kResultOk
        || view->getSize(&bounds) != kResultOk || !valid(bounds))
        throw std::runtime_error("This VST3 has no compatible Windows editor");
    auto private_parameters = host_parameters ? nullptr : std::make_unique<ParameterPipe>();
    auto& parameters = host_parameters ? *host_parameters : *private_parameters;
    const auto instance = GetModuleHandleW(nullptr);
    WNDCLASSW definition{};
    definition.lpfnWndProc = window_proc;
    definition.hInstance = instance;
    definition.lpszClassName = window_class;
    if (!RegisterClassW(&definition) && GetLastError() != ERROR_CLASS_ALREADY_EXISTS)
        throw std::runtime_error("Could not register the Windows VST3 window");
    const auto window = CreateWindowExW(0, window_class, window_title, WS_OVERLAPPEDWINDOW,
        CW_USEDEFAULT, CW_USEDEFAULT, bounds.getWidth(), bounds.getHeight(), nullptr, nullptr, instance, nullptr);
    if (!window)
        throw std::runtime_error("Could not create the Windows VST3 window");
    if (private_parameters && !parameters.start()) {
        DestroyWindow(window);
        throw std::runtime_error("Could not start the Windows editor parameter reader");
    }
    resize(window, bounds);
    Frame frame(window, controller);
    controller.setComponentHandler(&frame);
    view->setFrame(&frame);
    const auto attached = view->attached(window, kPlatformTypeHWND) == kResultOk;
    if (attached) {
        ShowWindow(window, SW_SHOW);
        std::cout << "WINDOWS_EDITOR_READY" << std::endl;
        MSG message{};
        while (GetMessageW(&message, nullptr, 0, 0) > 0) {
            if (!message.hwnd && message.message == parameter_input) {
                const bool keep_open = frame.sync_parameters(parameters.payload());
                if (keep_open || host_parameters) parameters.release();
                if (!keep_open) break;
            } else {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        view->removed();
    }
    view->setFrame(nullptr);
    controller.setComponentHandler(nullptr);
    DestroyWindow(window);
    if (!attached)
        throw std::runtime_error("VST3 editor refused its HWND parent");
    return 0;
}

int run_windows_editor_host(int (*open_editor)(const std::string&, const std::string&))
{
    ParameterPipe parameters;
    if (!parameters.start()) return 1;
    host_parameters = &parameters;
    std::cout << "WINDOWS_HOST_READY" << std::endl;
    std::string input;
    MSG message{};
    while (GetMessageW(&message, nullptr, 0, 0) > 0) {
        if (message.hwnd || message.message != parameter_input) {
            TranslateMessage(&message);
            DispatchMessageW(&message);
            continue;
        }
        input.append(parameters.payload());
        parameters.release();
        const auto end = input.find('\n');
        if (end == std::string::npos) {
            if (input.size() > input_buffer_size) break;
            continue;
        }
        const auto request = input.substr(0, end);
        input.clear();
        if (request == "QUIT") break;
        if (request == "CLOSE") {
            std::cout << "WINDOWS_EDITOR_CLOSED" << std::endl;
            continue;
        }
        constexpr std::string_view prefix = "OPEN\t";
        const auto separator = request.find('\t', prefix.size());
        if (request.rfind(prefix, 0) != 0 || separator == std::string::npos) continue;
        const auto name = request.substr(prefix.size(), separator - prefix.size());
        const auto id = request.substr(separator + 1);
        if (name.size() <= 5 || name.find_first_of("\\/:\t\r") != std::string::npos
            || name.compare(name.size() - 5, 5, ".vst3") != 0
            || id.size() != 32 || id.find_first_not_of("0123456789ABCDEFabcdef") != std::string::npos) {
            std::cout << "WINDOWS_EDITOR_FAILED" << std::endl;
            continue;
        }
        const int status = open_editor("Z:\\plugins\\" + name, id);
        std::cout << (status == 0 ? "WINDOWS_EDITOR_CLOSED" : "WINDOWS_EDITOR_FAILED") << std::endl;
    }
    host_parameters = nullptr;
    return 0;
}
