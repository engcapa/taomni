#pragma once
#include "../bootstrap.h"
#include "../engine.h"
#include "control.h"

#include <atomic>
#include <string_view>
#include <utility>

namespace tao_browser::bootstrap {

// Only an installed module holding this launch's writer lock can release
// the blank-window bootstrap. Never consume a profile, nonce, mode or URL
// from process arguments, a page, or a renderer-owned pipe.
inline bool DiagnosticProfile(ULONG parent, const std::wstring& root) {
  if (!parent || !root.ends_with(L"\\cef") || root.size() >= MAX_PATH) return false;
  HANDLE process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, FALSE, parent);
  if (!process) return false;
  wchar_t path[MAX_PATH]{};
  DWORD n = MAX_PATH;
  const bool alive = QueryFullProcessImageNameW(process, 0, path, &n) &&
                     WaitForSingleObject(process, 0) == WAIT_TIMEOUT;
  CloseHandle(process);
  if (!alive) return false;
  const std::wstring host(path, n);
  constexpr std::wstring_view module = L"\\plugins\\tao-browser\\versions\\";
  constexpr std::wstring_view image = L"\\taomni-plugin-tao-browser.exe";
  const auto at = host.rfind(module);
  if (at == std::wstring::npos || !host.ends_with(image)) return false;
  const auto profile = host.substr(0, at);
  const auto version = at + module.size();
  if ((!profile.ends_with(L"\\com.taomni.app") && !profile.ends_with(L"\\com.taomni.app.qa")) ||
      version >= host.size() - image.size() ||
      host.find(L'\\', version) != host.size() - image.size()) return false;
  const auto base = profile + L"\\plugins\\tao-browser\\data\\volatile\\";
  if (!root.starts_with(base) || root.size() != base.size() + 36 + 4) return false;
  const auto id = root.substr(base.size(), 36);
  if (id[14] != L'4' || std::wstring_view(L"89ab").find(id[19]) == id.npos) return false;
  for (size_t i = 0; i < id.size(); ++i) {
    if (i == 8 || i == 13 || i == 18 || i == 23) {
      if (id[i] != L'-') return false;
    } else if (std::wstring_view(L"0123456789abcdef").find(id[i]) == id.npos) return false;
  }
  const auto owner = base + id;
  for (const auto& dir : {owner, root}) {
    const DWORD attr = GetFileAttributesW(dir.c_str());
    if (attr == INVALID_FILE_ATTRIBUTES || !(attr & FILE_ATTRIBUTE_DIRECTORY) ||
        (attr & FILE_ATTRIBUTE_REPARSE_POINT)) return false;
  }
  const auto marker = owner + L"\\.cef-owner";
  HANDLE file = CreateFileW(marker.c_str(), GENERIC_READ,
      FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr, OPEN_EXISTING,
      FILE_FLAG_OPEN_REPARSE_POINT, nullptr);
  if (file == INVALID_HANDLE_VALUE) return false;
  wchar_t canonical[MAX_PATH + 4]{};
  BY_HANDLE_FILE_INFORMATION info{};
  OVERLAPPED range{};
  const auto count = GetFinalPathNameByHandleW(file, canonical, MAX_PATH + 4, 0);
  const bool locked = count && count < MAX_PATH + 4 &&
      std::wstring(canonical, count) == L"\\\\?\\" + marker &&
      GetFileInformationByHandle(file, &info) && info.nNumberOfLinks == 1 &&
      !(info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY)) &&
      info.nFileSizeHigh == 0 && info.nFileSizeLow == 36 &&
      !LockFileEx(file, LOCKFILE_FAIL_IMMEDIATELY, 0, 1, 0, &range) &&
      GetLastError() == ERROR_LOCK_VIOLATION;
  CloseHandle(file);
  return locked;
}

inline bool AuthorizeDiagnostic(Pipe& control, Pipe& session, const Bootstrap& config,
                                ULONGLONG until) {
  const auto pid = control.Owner();
  if (!config.diagnostic || !config.ephemeral || !config.first.empty() || config.restricted ||
      config.relay || config.kind == Bootstrap::Kind::AuthenticatedRelay || !config.cache.empty() ||
      !pid || session.Owner() != pid || !DiagnosticProfile(pid, CefString(config.root).ToWString()) ||
      !control.Signal('J')) return false;
  // Not the Core's launch grant. This single-use challenge binds the two
  // independently authenticated handles to the same ephemeral engine.
  std::array<Bootstrap::Id, 6> challenge{};
  char ack = 0;
  const bool bound = session.Bytes(challenge.data(), sizeof(challenge), until) &&
      challenge.front() == config.ids.front() && challenge.back() != Bootstrap::Id{} &&
      control.Attest(challenge.data(), sizeof(challenge)) &&
      control.Bytes(&ack, 1, until) && ack == 'K';
  SecureZeroMemory(challenge.data(), sizeof(challenge));
  return bound;
}

// This is a separate protocol. No regular N/G approvals, reservations,
// credentials, frame transport, tools, or device grants are available.
class Diagnostic final {
 public:
  Diagnostic(Pipe& control, Pipe& session) : control_(control), session_(session) {}

  int Run(const CefMainArgs& args, void* sandbox, EngineLease lease) {
    if (!lease.diagnostic || !lease.route.Chrome() || !lease.route.ephemeral ||
        !lease.route.directory.empty() || lease.route.relay_port || lease.tools ||
        lease.web_downloads || lease.devices || lease.take) return 91;
    // Keep the signed bootstrap's out-of-process service topology and
    // hardware requirements. Actual unsandboxed tokens must be confirmed
    // by the owner before D can be returned. Never assert a sandbox receipt.
    lease.network = WindowsNetworkSandbox::StandardAppContainer;
    lease.angle = WindowsAngle::D3D11;
    lease.compact_gpu_directory = true;
    lease.qualified = lease.route.current = [this] { return Live(); };
    lease.route.worker_active = [] { return false; };
    lease.network_verified = [this](WindowsNetworkSandbox layout) {
      return layout == WindowsNetworkSandbox::StandardAppContainer && Verify(network_, 'U');
    };
    lease.graphics_verified = [this](WindowsAngle angle) {
      return angle == WindowsAngle::D3D11 && network_ && Verify(gpu_, 'H');
    };
    lease.child_launch = [this](Role role) {
      if (!Live()) return false;
      switch (role) {
        case Role::Gpu: return control_.Signal('g');
        case Role::Network: return control_.Signal('n');
        case Role::Renderer: return control_.Signal('r');
        case Role::Storage: return control_.Signal('s');
        default: return false;
      }
    };
    lease.admit = [this] { return network_ && gpu_ && Live(); };
    lease.diagnostic_visible = [this] { return !visible_ && Verify(visible_, 'D'); };
    lease.diagnostic_stop = [this] {
      DWORD size = 0;
      if (!session_.Pending(size) || size > 1) return Fail();
      if (!size) return false;
      char stop = 0;
      if (!session_.Bytes(&stop, 1, GetTickCount64() + 100) || stop != '!') return Fail();
      return true;
    };
    lease.retiring = [this] { return visible_ && Verify(retiring_, 'F'); };
    const int result = RunEngine(args, sandbox, std::move(lease));
    if (result) return result;
    return retiring_ && Live() && control_.Signal('Q') ? 0 : 92;
  }

 private:
  bool Live() const { return !failed_ && control_.Live() && session_.Live(); }
  bool Fail() { failed_ = true; return true; }
  bool Verify(std::atomic<bool>& done, char tag) {
    if (!Live()) return false;
    if (done) return true;
    char ack = 0;
    if (!CefCurrentlyOn(TID_UI) || !control_.Signal(tag) ||
        !control_.Bytes(&ack, 1, GetTickCount64() + 4500) || ack != tag) {
      failed_ = true;
      return false;
    }
    done = true;
    return true;
  }

  Pipe& control_;
  Pipe& session_;
  std::atomic<bool> failed_{false}, network_{false}, gpu_{false}, visible_{false}, retiring_{false};
};
}  // namespace tao_browser::bootstrap
