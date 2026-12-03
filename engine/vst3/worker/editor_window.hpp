#pragma once
#include <string>
#include <memory>

namespace Steinberg::Vst { class IEditController; }

int run_vst3_editor(Steinberg::Vst::IEditController& controller);
#ifdef _WIN32
struct WindowsEditorPlugin {
    virtual ~WindowsEditorPlugin() = default;
    virtual Steinberg::Vst::IEditController& controller() const = 0;
};
using WindowsEditorLoad = std::unique_ptr<WindowsEditorPlugin> (*)(const std::string&, const std::string&);
int run_windows_editor_host(WindowsEditorLoad load);
#endif
