#pragma once

#include <windows.h>

#include <algorithm>
#include <string>
#include <string_view>

namespace qa {

inline bool LowerHex(std::wstring_view value, size_t length) {
  return value.size() == length &&
         std::all_of(value.begin(), value.end(), [](wchar_t ch) {
           return (ch >= L'0' && ch <= L'9') || (ch >= L'a' && ch <= L'f');
         });
}

// bootstrap_win.cc sets the browser working directory to the executable
// directory before calling RunWinMain. Resolve the independent data root from
// the verified application location and a fixed-length identifier instead.
// Neither environment input nor a command-line argument can supply a path.
inline std::wstring RunDirectory(std::wstring_view executable,
                                 std::wstring_view run_id) {
  constexpr std::wstring_view prefix = L"\\Temp\\TaomniCefQA-";
  constexpr std::wstring_view middle =
      L"\\com.taomni.app.qa\\plugins\\tao-browser\\runtime\\0.0.1-qa.1-";
  constexpr std::wstring_view image = L"\\taomni_cef_qa.exe";
  constexpr std::wstring_view owner = L"\\com.taomni.app.qa";
  const auto marker = executable.rfind(prefix);
  if (marker == std::wstring_view::npos || marker < 3 ||
      executable.substr(1, 2) != L":\\" ||
      executable.find_first_of(L"/:", 2) != std::wstring_view::npos ||
      executable.find(L"\\..\\") != std::wstring_view::npos ||
      executable.find(L"\\.\\") != std::wstring_view::npos ||
      !LowerHex(run_id, 16)) {
    return {};
  }
  const auto nonce = marker + prefix.size();
  // The isolated package nonce owns exactly one compact execution tree.
  // Its digest prefix is checked against the installed archive by the parent.
  constexpr std::wstring_view compact = L"\\g-";
  const auto leaf = nonce + 32;
  if (executable.size() == leaf + compact.size() + 12 + image.size() &&
      LowerHex(executable.substr(nonce, 32), 32) &&
      executable.substr(leaf, compact.size()) == compact &&
      LowerHex(executable.substr(leaf + compact.size(), 12), 12) &&
      executable.substr(leaf + compact.size() + 12) == image) {
    return std::wstring(executable.substr(0, leaf)) + std::wstring(owner) +
           L"\\run-" + std::wstring(run_id);
  }
  const auto instance = nonce + 32 + middle.size();
  if (executable.size() != instance + 33 + image.size() ||
      !LowerHex(executable.substr(nonce, 32), 32) ||
      executable.substr(nonce + 32, middle.size()) != middle ||
      !LowerHex(executable.substr(instance, 16), 16) ||
      executable[instance + 16] != L'-' ||
      !LowerHex(executable.substr(instance + 17, 16), 16) ||
      executable.substr(instance + 33) != image) {
    return {};
  }
  return std::wstring(executable.substr(0, nonce + 32 + owner.size())) +
         L"\\run-" + std::wstring(run_id);
}

inline bool OrdinaryPath(const std::wstring& path, bool directory) {
  const auto attributes = GetFileAttributesW(path.c_str());
  return attributes != INVALID_FILE_ATTRIBUTES &&
         !(attributes & FILE_ATTRIBUTE_REPARSE_POINT) &&
         !!(attributes & FILE_ATTRIBUTE_DIRECTORY) == directory;
}

inline std::wstring ReadRunDirectory() {
  wchar_t id[17] = {};
  wchar_t path[MAX_PATH] = {};
  const auto length = GetModuleFileNameW(nullptr, path, MAX_PATH);
  if (!length || length >= MAX_PATH ||
      GetEnvironmentVariableW(L"TAOMNI_CEF_QA_RUN_ID", id, 17) != 16 ||
      !SetEnvironmentVariableW(L"TAOMNI_CEF_QA_RUN_ID", nullptr)) {
    return {};
  }
  const auto root = RunDirectory(path, id);
  if (root.empty() || !OrdinaryPath(root, true) ||
      !OrdinaryPath(root + L"\\profile", true) ||
      !OrdinaryPath(root + L"\\profile\\Local State", false)) {
    return {};
  }
  return root;
}

}  // namespace qa
