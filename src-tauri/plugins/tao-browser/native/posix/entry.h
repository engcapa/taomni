#pragma once
#include "include/cef_app.h"

namespace tao_browser::posix_host {
constexpr int kControl = 202;
int Run(const CefMainArgs& args, bool (*quit_requested)());
}  // namespace tao_browser::posix_host
