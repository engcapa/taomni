#pragma once

#include "include/cef_command_line.h"
#include "windows_network.h"

#include <windows.h>

namespace tao_browser {

// CEF 158 has a void pre-launch callback. Refuse an executable before
// the broker runs. An ordinary file mapped as the
// current executable cannot be a directory. Never supply a substitute binary,
// an empty program, a relative path or anything from a caller or environment.
// The Job observer independently rejects ANY unapproved child process.
inline bool RefuseExecutable(CefRefPtr<CefCommandLine> args) {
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

// Chromium queues this unsandboxed service even for an empty context.
inline bool DenyOptionalMetrics(WindowsNetworkPolicy& policy, CefRefPtr<CefCommandLine> args) {
  return policy.TryRejectMetrics(args->GetSwitchValue("type").ToString(),
                                 args->GetSwitchValue("utility-sub-type").ToString(),
                                 args->GetSwitchValue("service-sandbox-type").ToString()) &&
         RefuseExecutable(args);
}

}  // namespace tao_browser
