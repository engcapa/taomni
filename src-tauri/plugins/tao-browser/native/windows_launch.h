#pragma once

#include "include/cef_command_line.h"
#include "windows_network.h"

#include <windows.h>

namespace tao_browser {

// CEF 158 has a void pre-launch callback. Windows Chromium queues the optional
// ProcessorMetrics service unconditionally and requests *no* sandbox for it.
// Refuse its executable before the broker runs. An ordinary file mapped as the
// current executable cannot be a directory. Never supply a substitute binary,
// an empty program, a relative path or anything from a caller or environment.
// The Job observer independently rejects ANY actual ProcessorMetrics process.
inline bool DenyOptionalMetrics(WindowsNetworkPolicy& policy, CefRefPtr<CefCommandLine> args) {
  if (!policy.TryRejectMetrics(args->GetSwitchValue("type").ToString(),
                               args->GetSwitchValue("utility-sub-type").ToString(),
                               args->GetSwitchValue("service-sandbox-type").ToString())) return false;
  wchar_t module[MAX_PATH] = {};
  const DWORD size = GetModuleFileNameW(nullptr, module, MAX_PATH);
  if (args->IsReadOnly() || !size || size >= MAX_PATH) return false;
  const std::wstring image(module, size);
  const auto attributes = GetFileAttributesW(module);
  if (image.substr(1, 2) != L":\\" || args->GetProgram().ToWString() != image ||
      attributes == INVALID_FILE_ATTRIBUTES ||
      (attributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT))) return false;
  const auto rejected = image + L"\\denied.exe";
  args->SetProgram(rejected);
  return args->GetProgram().ToWString() == rejected;
}

}  // namespace tao_browser
