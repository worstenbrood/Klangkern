#pragma once
#include <string>

namespace Steinberg::Vst { class IEditController; }

int run_vst3_editor(Steinberg::Vst::IEditController& controller);
#ifdef _WIN32
int run_windows_editor_host(int (*open_editor)(const std::string&, const std::string&));
#endif
