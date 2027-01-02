#pragma once
#include <windows.h>
#include <tlhelp32.h>
#include <algorithm>
#include <array>
#include <cstdint>
#include <string>

namespace tao_browser::bootstrap {
// Separate, one-shot pipes for native admission and the existing multiplexed
// frame protocol. Never inherit the handles or names into Chromium children.
class Pipe final {
 public:
  Pipe() = default;
  Pipe(const Pipe&) = delete;
  Pipe& operator=(const Pipe&) = delete;
  ~Pipe() { if (handle_ != INVALID_HANDLE_VALUE) CloseHandle(handle_); }

  bool Attach(bool data) {
    BOOL member = FALSE;
    const auto key = data ? L"TAOMNI_BROWSER_DATA" : L"TAOMNI_BROWSER_CONTROL";
    wchar_t id[33]{};
    if (handle_ != INVALID_HANDLE_VALUE ||
        !IsProcessInJob(GetCurrentProcess(), nullptr, &member) || !member ||
        GetEnvironmentVariableW(key, id, 33) != 32 || !SetEnvironmentVariableW(key, nullptr) ||
        !std::all_of(id, id + 32, [](wchar_t c) {
          return (c >= L'a' && c <= L'f') || (c >= L'0' && c <= L'9');
        })) return false;
    const auto name = std::wstring(L"\\\\.\\pipe\\TaomniBrowser-") + id;
    handle_ = CreateFileW(name.c_str(), GENERIC_READ | GENERIC_WRITE, 0, nullptr,
                          OPEN_EXISTING, SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION, nullptr);
    ULONG pid = 0;
    return handle_ != INVALID_HANDLE_VALUE && GetNamedPipeServerProcessId(handle_, &pid) &&
           pid && pid == Parent() && SetHandleInformation(handle_, HANDLE_FLAG_INHERIT, 0) &&
           (!data || (SetStdHandle(STD_INPUT_HANDLE, handle_) &&
                      SetStdHandle(STD_OUTPUT_HANDLE, handle_)));
  }

  // The diagnostic branch checks that both ends of its challenge
  // belong to this live parent, separately from the ordinary OSR stream.
  ULONG Owner() const {
    ULONG pid = 0;
    return GetNamedPipeServerProcessId(handle_, &pid) && pid == Parent() ? pid : 0;
  }

  bool Pending(DWORD& size) const {
    return PeekNamedPipe(handle_, nullptr, 0, nullptr, &size, nullptr) != FALSE;
  }

  bool Live() const {
    DWORD available = 0;
    return PeekNamedPipe(handle_, nullptr, 0, nullptr, &available, nullptr) != FALSE;
  }

  bool Signal(char event) const {
    DWORD sent = 0;
    return WriteFile(handle_, &event, 1, &sent, nullptr) && sent == 1;
  }

  bool Attest(const void* ids, DWORD size) const {
    DWORD sent = 0;
    return size == 96 && WriteFile(handle_, ids, size, &sent, nullptr) && sent == size;
  }

  bool LoadError(int code) const {
    const uint32_t magnitude = 0u - static_cast<uint32_t>(code);
    const uint8_t bytes[] = {'E', static_cast<uint8_t>(magnitude),
                             static_cast<uint8_t>(magnitude >> 8)};
    DWORD sent = 0;
    return WriteFile(handle_, bytes, sizeof(bytes), &sent, nullptr) && sent == sizeof(bytes);
  }

  bool Bytes(void* dst, DWORD size, ULONGLONG deadline) const {
    while (GetTickCount64() < deadline) {
      DWORD n = 0;
      if (!PeekNamedPipe(handle_, nullptr, 0, nullptr, &n, nullptr)) return false;
      if (n >= size) return ReadFile(handle_, dst, size, &n, nullptr) && n == size;
      Sleep(1);
    }
    return false;
  }
  bool Text(std::string& dst, DWORD limit, ULONGLONG deadline) const {
    uint32_t size = 0;
    if (!Bytes(&size, sizeof(size), deadline) || size > limit) return false;
    dst.resize(size);
    return !size || (Bytes(dst.data(), size, deadline) && dst.find('\0') == std::string::npos);
  }

 private:
  static ULONG Parent() {
    auto snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
    if (snapshot == INVALID_HANDLE_VALUE) return 0;
    PROCESSENTRY32W entry{};
    entry.dwSize = sizeof(entry);
    ULONG pid = 0;
    if (Process32FirstW(snapshot, &entry)) {
      do {
        if (entry.th32ProcessID == GetCurrentProcessId()) {
          pid = entry.th32ParentProcessID;
          break;
        }
      } while (Process32NextW(snapshot, &entry));
    }
    CloseHandle(snapshot);
    return pid;
  }
  HANDLE handle_ = INVALID_HANDLE_VALUE;
};
}  // namespace tao_browser::bootstrap
