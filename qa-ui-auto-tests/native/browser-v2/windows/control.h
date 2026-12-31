#pragma once

#include <windows.h>
#include <tlhelp32.h>

#include "../surface/qa_surface_command.h"

#include <algorithm>
#include <array>
#include <string>
#include <string_view>

namespace qa {

// The supervisor creates a fresh, local, single-instance pipe and checks the
// client's PID before sending anything. The bootstrap in turn authenticates
// the server against its actual parent. No inherited handles or command-line
// credentials. The pipe name is removed before starting CEF subprocesses.
class Control final {
 public:
  Control() = default;
  Control(const Control&) = delete;
  Control& operator=(const Control&) = delete;
  ~Control() {
    if (pipe_ != INVALID_HANDLE_VALUE) {
      CloseHandle(pipe_);
    }
  }

  bool Connected() const {
    DWORD bytes = 0;
    return pipe_ != INVALID_HANDLE_VALUE &&
           PeekNamedPipe(pipe_, nullptr, 0, nullptr, &bytes, nullptr);
  }

  bool UseForSession() const {
    return Connected() && SetStdHandle(STD_INPUT_HANDLE, pipe_) &&
           SetStdHandle(STD_OUTPUT_HANDLE, pipe_);
  }

  bool Connect(bool session = false) {
    BOOL in_job = FALSE;
    if (!IsProcessInJob(GetCurrentProcess(), nullptr, &in_job) || !in_job) {
      return false;
    }
    wchar_t id[33] = {};
    const auto* key = session ? L"TAOMNI_CEF_QA_DATA" : L"TAOMNI_CEF_QA_PIPE";
    if (GetEnvironmentVariableW(key, id, 33) != 32 ||
        !SetEnvironmentVariableW(key, nullptr) ||
        !std::all_of(id, id + 32, [](wchar_t c) {
          return (c >= 'a' && c <= 'f') || (c >= '0' && c <= '9');
        })) {
      return false;
    }
    const std::wstring path = std::wstring(L"\\\\.\\pipe\\TaomniCefQA-") + id;
    pipe_ = CreateFileW(path.c_str(), GENERIC_READ | GENERIC_WRITE, 0, nullptr,
                        OPEN_EXISTING, SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                        nullptr);
    ULONG server = 0;
    return pipe_ != INVALID_HANDLE_VALUE &&
           GetNamedPipeServerProcessId(pipe_, &server) && server != 0 &&
           server == ParentPid();
  }

  // A single parent write contains the GPU approval followed by the route
  // ticket. Refuse incomplete, unsolicited or coalesced approval messages.
  bool ReadRelay(std::array<char, 96>& data) const {
    DWORD bytes = 0;
    return PeekNamedPipe(pipe_, nullptr, 0, nullptr, &bytes, nullptr) && bytes == data.size() &&
           ReadFile(pipe_, data.data(), static_cast<DWORD>(data.size()), &bytes, nullptr) &&
           bytes == data.size();
  }

  bool Send(std::string line) const {
    line.push_back('\n');
    DWORD bytes = 0;
    return line.size() <= 512 &&
           WriteFile(pipe_, line.data(), static_cast<DWORD>(line.size()),
                     &bytes, nullptr) && bytes == line.size();
  }

  // Legacy commands remain one byte. A workbench packet must arrive in full
  // before its header is consumed. Never block the CEF UI thread for input.
  char Poll(Command* packet = nullptr) const {
    DWORD bytes = 0;
    char prefix = 0;
    if (!PeekNamedPipe(pipe_, &prefix, 1, nullptr, &bytes, nullptr)) {
      return '!';
    }
    if (!bytes) {
      return '\0';
    }
    if (prefix == 'W') {
      if (!packet) return '!';
      char raw[sizeof(Command) + 1];
      if (bytes < sizeof(raw)) return 0;
      if (!ReadFile(pipe_, raw, sizeof(raw), &bytes, nullptr) ||
          bytes != sizeof(raw)) return '!';
      CopyMemory(packet, raw + 1, sizeof(Command));
      return packet->Valid() ? 'W' : '!';
    }
    char command = 0;
    return ReadFile(pipe_, &command, 1, &bytes, nullptr) && bytes == 1 && command
               ? command
               : '!';
  }

 private:
  static DWORD ParentPid() {
    const HANDLE snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
    if (snapshot == INVALID_HANDLE_VALUE) {
      return 0;
    }
    PROCESSENTRY32W entry{};
    entry.dwSize = sizeof(entry);
    DWORD pid = 0;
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

  HANDLE pipe_ = INVALID_HANDLE_VALUE;
};

}  // namespace qa
