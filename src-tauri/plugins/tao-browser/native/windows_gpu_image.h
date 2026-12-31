#pragma once

#include "include/cef_command_line.h"

#include <windows.h>
#include <cstring>
#include <string>

namespace tao_browser {

// The owner chooses the verified execution tree before starting the browser.
// Keep compact native paths unchanged even on volumes without 8.3 aliases.
// Longer installations can only use a pre-existing alias for the same image.
constexpr size_t kMaxGpuDirectoryUnits = 96;
inline bool SameGpuImage(const std::wstring& path, FILE_ID_INFO& id) {
  HANDLE file = CreateFileW(path.c_str(), FILE_READ_ATTRIBUTES, FILE_SHARE_READ,
                            nullptr, OPEN_EXISTING, FILE_FLAG_OPEN_REPARSE_POINT, nullptr);
  if (file == INVALID_HANDLE_VALUE) return false;
  FILE_ATTRIBUTE_TAG_INFO info{};
  bool ok = GetFileInformationByHandleEx(file, FileAttributeTagInfo, &info, sizeof(info)) &&
            !(info.FileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT)) &&
            GetFileInformationByHandleEx(file, FileIdInfo, &id, sizeof(id));
  CloseHandle(file);
  return ok;
}

inline bool UseExistingGpuDirectory(CefRefPtr<CefCommandLine> command) {
  if (!command || command->GetSwitchValue("type") != "gpu-process") return false;
  const auto image = command->GetProgram().ToWString();
  const auto split = image.rfind(L'\\');
  if (split == std::wstring::npos || split < 3 || image.size() >= MAX_PATH ||
      image.substr(1, 2) != L":\\" || image.find_first_of(L"/:", 2) != std::wstring::npos)
    return false;
  wchar_t own[MAX_PATH]{}, alias[MAX_PATH]{}, expanded[MAX_PATH]{};
  if (GetModuleFileNameW(nullptr, own, MAX_PATH) != image.size() ||
      _wcsicmp(own, image.c_str())) return false;
  const auto dir = image.substr(0, split);
  // A short canonical path is sufficient. Never query or create an alias here.
  if (dir.size() <= kMaxGpuDirectoryUnits) {
    FILE_ID_INFO original{};
    return GetLongPathNameW(image.c_str(), expanded, MAX_PATH) == image.size() &&
           !_wcsicmp(expanded, own) && SameGpuImage(image, original);
  }
  const DWORD size = GetShortPathNameW(dir.c_str(), alias, MAX_PATH);
  if (!size || size > kMaxGpuDirectoryUnits ||
      GetLongPathNameW(alias, expanded, MAX_PATH) != dir.size() ||
      _wcsicmp(dir.c_str(), expanded)) return false;
  const auto compact = std::wstring(alias) + image.substr(split);
  FILE_ID_INFO original{}, selected{};
  if (!SameGpuImage(image, original) || !SameGpuImage(compact, selected) ||
      original.VolumeSerialNumber != selected.VolumeSerialNumber ||
      std::memcmp(&original.FileId, &selected.FileId, sizeof(original.FileId))) return false;
  command->SetProgram(compact);
  return command->GetProgram().ToWString() == compact;
}
}  // namespace tao_browser
