#define WIN32_LEAN_AND_MEAN
#include <windows.h>

#include "editor_window.hpp"
#include "pluginterfaces/gui/iplugview.h"
#include "pluginterfaces/vst/ivsteditcontroller.h"

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdio>
#include <iostream>
#include <memory>
#include <map>
#include <sstream>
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
constexpr UINT close_editor = WM_APP + 2;
constexpr UINT request_repaint = WM_APP + 3;
constexpr UINT_PTR repaint_timer = 1;
constexpr UINT repaint_interval_ms = 33;
constexpr wchar_t repaint_pending[] = L"KlangkernRepaintPending";
constexpr unsigned maximum_editors = 16;
constexpr std::size_t default_hidden_editors = 2;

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

void repaint_editor(HWND window)
{
    RedrawWindow(window, nullptr, nullptr, RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW);
}

class Frame final : public IPlugFrame, public IComponentHandler {
public:
    Frame(HWND window, IEditController& controller, unsigned editor = 0)
        : window(window), controller(controller), editor(editor) {}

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
        if (editor) PostMessageW(window, request_repaint, 0, 0);
        const auto written = editor ? std::printf("EDIT %u %u %.9g\n", editor, id, value)
                                    : std::printf("%u %.9g\n", id, value);
        return written > 0 && std::fflush(stdout) == 0 ? kResultOk : kResultFalse;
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
            if (std::sscanf(input.substr(0, end).c_str(), "%u %lf", &id, &value) == 2)
                set_parameter(id, value);
            input.erase(0, end + 1);
        }
        if (input.size() > input_buffer_size) input.clear();
        return true;
    }

    void set_parameter(ParamID id, ParamValue value)
    {
        if (!std::isfinite(value) || value < 0 || value > 1) return;
        syncing = true;
        controller.setParamNormalized(id, value);
        syncing = false;
    }

private:
    HWND window;
    IEditController& controller;
    unsigned editor;
    std::string input;
    bool syncing{};
};

LRESULT CALLBACK window_proc(HWND window, UINT message, WPARAM wparam, LPARAM lparam)
{
    if (message == request_repaint) {
        if (!GetPropW(window, repaint_pending)
            && SetTimer(window, repaint_timer, repaint_interval_ms, nullptr))
            SetPropW(window, repaint_pending, reinterpret_cast<HANDLE>(repaint_timer));
        return 0;
    }
    if (message == WM_TIMER && wparam == repaint_timer) {
        KillTimer(window, repaint_timer);
        RemovePropW(window, repaint_pending);
        if (IsWindowVisible(window)) repaint_editor(window);
        return 0;
    }
    if (message == WM_CLOSE) {
        const auto editor = GetWindowLongPtrW(window, GWLP_USERDATA);
        if (editor) PostThreadMessageW(GetCurrentThreadId(), close_editor, editor, 0);
        else PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(window, message, wparam, lparam);
}

HINSTANCE register_window_class()
{
    const auto instance = GetModuleHandleW(nullptr);
    WNDCLASSW definition{};
    definition.lpfnWndProc = window_proc;
    definition.hInstance = instance;
    definition.lpszClassName = window_class;
    if (!RegisterClassW(&definition) && GetLastError() != ERROR_CLASS_ALREADY_EXISTS)
        throw std::runtime_error("Could not register the Windows VST3 window");
    return instance;
}

class HostedWindow {
public:
    HostedWindow(std::unique_ptr<WindowsEditorPlugin> plugin, std::string name, std::string class_id)
        : plugin(std::move(plugin)), name(std::move(name)), class_id(std::move(class_id)) {}

    bool matches(const std::string& bundle, const std::string& class_uid) const
    {
        return name == bundle && class_id == class_uid;
    }

    void hide() { ShowWindow(window, SW_HIDE); }

    void repaint()
    {
        repaint_editor(window);
    }

    void show(int x, int y)
    {
        SetWindowPos(window, nullptr, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        ShowWindow(window, SW_SHOWNOACTIVATE);
    }

    void open(unsigned id, int x, int y)
    {
        auto& controller = plugin->controller();
        view = owned(controller.createView(ViewType::kEditor));
        ViewRect bounds;
        if (!view || view->isPlatformTypeSupported(kPlatformTypeHWND) != kResultOk
            || view->getSize(&bounds) != kResultOk || !valid(bounds))
            throw std::runtime_error("This VST3 has no compatible Windows editor");
        const auto title = std::wstring(window_title) + L" " + std::to_wstring(id);
        window = CreateWindowExW(0, window_class, title.c_str(), WS_OVERLAPPEDWINDOW,
            x, y, bounds.getWidth(), bounds.getHeight(), nullptr, nullptr, register_window_class(), nullptr);
        if (!window) throw std::runtime_error("Could not create the Windows VST3 window");
        SetWindowLongPtrW(window, GWLP_USERDATA, id);
        resize(window, bounds);
        frame = std::make_unique<Frame>(window, controller, id);
        controller.setComponentHandler(frame.get());
        view->setFrame(frame.get());
        attached = view->attached(window, kPlatformTypeHWND) == kResultOk;
        if (!attached) throw std::runtime_error("VST3 editor refused its HWND parent");
        ShowWindow(window, SW_SHOWNOACTIVATE);
    }

    ~HostedWindow()
    {
        if (attached) view->removed();
        if (frame) {
            view->setFrame(nullptr);
            plugin->controller().setComponentHandler(nullptr);
        }
        if (window) DestroyWindow(window);
    }

    void set_parameter(ParamID parameter, ParamValue value) { frame->set_parameter(parameter, value); }

private:
    std::unique_ptr<WindowsEditorPlugin> plugin;
    std::string name;
    std::string class_id;
    IPtr<IPlugView> view;
    HWND window{};
    std::unique_ptr<Frame> frame;
    bool attached{};
};
}

int run_vst3_editor(IEditController& controller)
{
    const auto view = owned(controller.createView(ViewType::kEditor));
    ViewRect bounds;
    if (!view || view->isPlatformTypeSupported(kPlatformTypeHWND) != kResultOk
        || view->getSize(&bounds) != kResultOk || !valid(bounds))
        throw std::runtime_error("This VST3 has no compatible Windows editor");
    ParameterPipe parameters;
    const auto instance = register_window_class();
    const auto window = CreateWindowExW(0, window_class, window_title, WS_OVERLAPPEDWINDOW,
        CW_USEDEFAULT, CW_USEDEFAULT, bounds.getWidth(), bounds.getHeight(), nullptr, nullptr, instance, nullptr);
    if (!window)
        throw std::runtime_error("Could not create the Windows VST3 window");
    if (!parameters.start()) {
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
                if (!keep_open) break;
                parameters.release();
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

int run_windows_editor_host(WindowsEditorLoad load)
{
    ParameterPipe parameters;
    if (!parameters.start()) return 1;
    std::cout << "WINDOWS_HOST_READY" << std::endl;
    std::map<unsigned, std::unique_ptr<HostedWindow>> windows;
    std::array<unsigned, maximum_editors> hidden_editors{};
    std::size_t hidden_limit = default_hidden_editors;
    const auto hidden = [&](unsigned id) {
        return std::find(hidden_editors.begin(), hidden_editors.end(), id);
    };
    const auto forget_hidden = [&](unsigned id) {
        const auto entry = hidden(id);
        if (entry != hidden_editors.end()) {
            std::move(entry + 1, hidden_editors.end(), entry);
            hidden_editors.back() = 0;
        }
    };
    std::string input;
    MSG message{};
    while (GetMessageW(&message, nullptr, 0, 0) > 0) {
        if (!message.hwnd && message.message == close_editor) {
            const auto id = static_cast<unsigned>(message.wParam);
            forget_hidden(id);
            windows.erase(id);
            continue;
        }
        if (message.hwnd || message.message != parameter_input) {
            TranslateMessage(&message);
            DispatchMessageW(&message);
            continue;
        }
        input.append(parameters.payload());
        parameters.release();
        for (auto end = input.find('\n'); end != std::string::npos; end = input.find('\n')) {
            std::istringstream request(input.substr(0, end));
            input.erase(0, end + 1);
            std::string operation;
            unsigned id{};
            if (!(request >> operation)) continue;
            if (operation == "QUIT") return 0;
            if (operation == "CACHE") {
                unsigned limit{};
                if (!(request >> limit) || limit > maximum_editors) continue;
                hidden_limit = limit;
                for (std::size_t index = limit; index < hidden_editors.size(); ++index) {
                    if (hidden_editors[index]) windows.erase(hidden_editors[index]);
                    hidden_editors[index] = 0;
                }
                continue;
            }
            if (!(request >> id) || !id || id > maximum_editors) continue;
            if (operation == "CLOSE") {
                const auto editor = windows.find(id);
                if (editor == windows.end() || hidden(id) != hidden_editors.end()) continue;
                if (!hidden_limit) {
                    windows.erase(editor);
                    continue;
                }
                editor->second->hide();
                const auto end = hidden_editors.begin() + hidden_limit;
                if (*(end - 1)) windows.erase(*(end - 1));
                std::move_backward(hidden_editors.begin(), end - 1, end);
                hidden_editors.front() = id;
            } else if (operation == "REPAINT") {
                const auto editor = windows.find(id);
                if (editor != windows.end() && hidden(id) == hidden_editors.end())
                    editor->second->repaint();
            } else if (operation == "PARAM") {
                unsigned parameter;
                double value;
                const auto editor = windows.find(id);
                if (editor != windows.end() && request >> parameter >> value)
                    editor->second->set_parameter(parameter, value);
            } else if (operation == "OPEN") {
                try {
                    int x{}, y{};
                    std::string name, class_id;
                    if (!(request >> x >> y >> class_id) || x < 0 || y < 0 || x > 10000 || y > 10000
                        || !std::getline(request >> std::ws, name)
                        || name.size() <= 5 || name.find_first_of("\\/:\t\r") != std::string::npos
                        || name.compare(name.size() - 5, 5, ".vst3") != 0
                        || class_id.size() != 32
                        || class_id.find_first_not_of("0123456789ABCDEFabcdef") != std::string::npos)
                        throw std::runtime_error("Invalid Windows editor open request");
                    const auto previous = windows.find(id);
                    forget_hidden(id);
                    if (previous != windows.end() && previous->second->matches(name, class_id)) {
                        previous->second->show(x, y);
                    } else {
                        windows.erase(id);
                        auto plugin = load("Z:\\plugins\\" + name, class_id);
                        auto editor = std::make_unique<HostedWindow>(
                            std::move(plugin), std::move(name), std::move(class_id));
                        editor->open(id, x, y);
                        windows.emplace(id, std::move(editor));
                    }
                    std::cout << "READY " << id << std::endl;
                } catch (const std::exception& error) {
                    std::cerr << "Windows editor " << id << ": " << error.what() << '\n';
                    std::cout << "FAILED " << id << std::endl;
                }
            }
        }
        if (input.size() > input_buffer_size) break;
    }
    return 0;
}
