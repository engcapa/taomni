// Windows QA-only comparison host. No CEF headers, imports or engine settings.
// The external supervisor owns a kill-on-close Job and verifies the complete
// runtime and Authenticode identity before launching either signed entry.
#include <windows.h>
#include <bcrypt.h>
#include <shellapi.h>
#include <softpub.h>
#include <wintrust.h>

#include <array>
#include <string>

#include "control.h"
#include "qa_profile.h"

namespace {

class Handle final {
 public:
  explicit Handle(HANDLE value = nullptr) : value_(value) {}
  ~Handle() {
    if (value_ && value_ != INVALID_HANDLE_VALUE) {
      CloseHandle(value_);
    }
  }
  Handle(const Handle&) = delete;
  Handle& operator=(const Handle&) = delete;
  HANDLE get() const { return value_; }

 private:
  HANDLE value_;
};

std::wstring PipeId() {
  std::array<unsigned char, 16> random = {};
  if (BCryptGenRandom(nullptr, random.data(), static_cast<ULONG>(random.size()),
                      BCRYPT_USE_SYSTEM_PREFERRED_RNG) != 0) {
    return {};
  }
  constexpr wchar_t digits[] = L"0123456789abcdef";
  std::wstring result;
  for (const auto byte : random) {
    result += digits[byte >> 4];
    result += digits[byte & 15];
  }
  return result;
}

bool Trusted(const std::wstring& path) {
  WINTRUST_FILE_INFO file = {};
  file.cbStruct = sizeof(file);
  file.pcwszFilePath = path.c_str();
  WINTRUST_DATA data = {};
  data.cbStruct = sizeof(data);
  data.dwUIChoice = WTD_UI_NONE;
  data.dwUnionChoice = WTD_CHOICE_FILE;
  data.pFile = &file;
  data.dwProvFlags = WTD_CACHE_ONLY_URL_RETRIEVAL;
  GUID policy = WINTRUST_ACTION_GENERIC_VERIFY_V2;
  return WinVerifyTrust(static_cast<HWND>(INVALID_HANDLE_VALUE), &policy,
                        &data) == ERROR_SUCCESS;
}

// Peer PID comparisons are against held process objects and cannot be
// supplied in a message. The child independently checks the server against
// its actual parent before sending its first receipt.
bool ConnectChild(HANDLE pipe, HANDLE child, DWORD expected) {
  const auto start = GetTickCount64();
  while (GetTickCount64() - start < 10000) {
    if (WaitForSingleObject(child, 0) != WAIT_TIMEOUT) {
      return false;
    }
    if (!ConnectNamedPipe(pipe, nullptr)) {
      const auto error = GetLastError();
      if (error == ERROR_PIPE_LISTENING) {
        Sleep(2);
        continue;
      }
      if (error != ERROR_PIPE_CONNECTED) {
        return false;
      }
    }
    ULONG pid = 0;
    return GetNamedPipeClientProcessId(pipe, &pid) && pid == expected &&
           GetProcessId(child) == expected;
  }
  return false;
}

int Relay(qa::Control& parent, HANDLE pipe, HANDLE child) {
  std::string pending;
  bool disconnected = false;
  const auto start = GetTickCount64();
  size_t total = 0;
  while (GetTickCount64() - start < 30000) {
    char data[4096];
    DWORD bytes = 0;
    if (!disconnected && !ReadFile(pipe, data, sizeof(data), &bytes, nullptr)) {
      const auto error = GetLastError();
      if (error == ERROR_BROKEN_PIPE || error == ERROR_PIPE_NOT_CONNECTED) {
        disconnected = true;
      } else if (error != ERROR_NO_DATA) {
        return 106;
      }
    }
    if (bytes) {
      total += bytes;
      if (total > 65536) {
        return 107;
      }
      for (DWORD i = 0; i < bytes; ++i) {
        const auto ch = data[i];
        if (ch == '\n') {
          if (pending.empty() || pending.starts_with("host-") ||
              !parent.Send(pending)) {
            return 108;
          }
          pending.clear();
        } else if (ch >= ' ' && ch <= '~' && pending.size() < 511) {
          pending += ch;
        } else {
          return 109;
        }
      }
      continue;
    }
    // A final empty read after the process is signaled also counts as a
    // drained pipe when a nonblocking server reports ERROR_NO_DATA.
    if (WaitForSingleObject(child, 0) == WAIT_OBJECT_0) {
      DWORD code = 0;
      if (!pending.empty() || !GetExitCodeProcess(child, &code) ||
          !parent.Send("host-exit " + std::to_string(code))) {
        return 110;
      }
      return code == 0 ? 0 : 111;
    }
    const char command = parent.Poll();
    if (command) {
      DWORD sent = 0;
      if (disconnected || (command != 'H' && command != 'F' && command != 'Q') ||
          !WriteFile(pipe, &command, 1, &sent, nullptr) || sent != 1) {
        return 112;
      }
    }
    Sleep(2);
  }
  return 113;
}

int Supervise(qa::Control& parent, const std::wstring& executable,
              const std::wstring& directory) {
  // A lost small host must also release the CEF tree when the outer
  // supervisor survives. Bind a second Job before the first instruction.
  Handle job(CreateJobObjectW(nullptr, nullptr));
  JOBOBJECT_EXTENDED_LIMIT_INFORMATION limits = {};
  limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
  if (!job.get() ||
      !SetInformationJobObject(job.get(), JobObjectExtendedLimitInformation,
                               &limits, sizeof(limits))) {
    return 100;
  }

  const auto nonce = PipeId();
  const auto name = L"\\\\.\\pipe\\TaomniCefQA-" + nonce;
  if (nonce.empty()) {
    return 101;
  }
  Handle pipe(CreateNamedPipeW(
      name.c_str(), PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
      PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
      1, 4096, 16384, 0, nullptr));
  if (pipe.get() == INVALID_HANDLE_VALUE ||
      !SetEnvironmentVariableW(L"TAOMNI_CEF_QA_PIPE", nonce.c_str())) {
    return 102;
  }
  PROCESS_INFORMATION info = {};
  STARTUPINFOW startup = {};
  startup.cb = sizeof(startup);
  auto command = L"\"" + executable + L"\"";
  const BOOL created = CreateProcessW(
      executable.c_str(), command.data(), nullptr, nullptr, FALSE,
      CREATE_SUSPENDED | CREATE_NO_WINDOW, nullptr, directory.c_str(),
      &startup, &info);
  SetEnvironmentVariableW(L"TAOMNI_CEF_QA_PIPE", nullptr);
  SetEnvironmentVariableW(L"TAOMNI_CEF_QA_RUN_ID", nullptr);
  if (!created) {
    return 103;
  }
  Handle child(info.hProcess);
  Handle thread(info.hThread);
  BOOL assigned = FALSE;
  if (!AssignProcessToJobObject(job.get(), child.get()) ||
      !IsProcessInJob(child.get(), job.get(), &assigned) || !assigned ||
      !parent.Send("host-child " + std::to_string(info.dwProcessId)) ||
      ResumeThread(thread.get()) != 1) {
    TerminateProcess(child.get(), 100);
    WaitForSingleObject(child.get(), 2000);
    return 104;
  }
  if (!ConnectChild(pipe.get(), child.get(), info.dwProcessId)) {
    return 105;
  }
  return Relay(parent, pipe.get(), child.get());
}

}  // namespace

int WINAPI wWinMain(HINSTANCE, HINSTANCE, LPWSTR, int) {
  int argc = 0;
  auto* argv = CommandLineToArgvW(GetCommandLineW(), &argc);
  if (!argv) {
    return 95;
  }
  LocalFree(argv);
  qa::Control parent;
  if (argc != 1 || !parent.Connect()) {
    return 96;
  }
  wchar_t path[MAX_PATH] = {};
  wchar_t id[17] = {};
  const auto length = GetModuleFileNameW(nullptr, path, MAX_PATH);
  if (!length || length >= MAX_PATH ||
      GetEnvironmentVariableW(L"TAOMNI_CEF_QA_RUN_ID", id, 17) != 16) {
    return 97;
  }
  const std::wstring host(path);
  constexpr std::wstring_view suffix = L"\\taomni_cef_host_qa.exe";
  if (!host.ends_with(suffix)) {
    return 98;
  }
  const auto executable = host.substr(0, host.size() - suffix.size()) +
                          L"\\taomni_cef_qa.exe";
  const auto directory = qa::RunDirectory(executable, id);
  if (directory.empty() || !qa::OrdinaryPath(directory, true) ||
      !qa::OrdinaryPath(executable, false) || !Trusted(host) ||
      !Trusted(executable)) {
    return 99;
  }
  const auto result = Supervise(parent, executable, directory);
  if (result) {
    parent.Send("host-error " + std::to_string(result));
  }
  return result;
}
