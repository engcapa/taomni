#pragma once

#include "control.h"
#include "include/cef_task.h"
#include "../../../../src-tauri/plugins/tao-browser/native/engine.h"

#include <algorithm>
#include <array>
#include <atomic>
#include <string>

namespace qa {

// The signed control receives port numbers for the supervisor's fixed
// localhost fixtures. There is no externally supplied URL or page policy.
inline unsigned EnginePort(const wchar_t* key) {
  wchar_t value[6]{};
  const DWORD size = GetEnvironmentVariableW(key, value, 6);
  if (size < 4 || size > 5 || !SetEnvironmentVariableW(key, nullptr)) return 0;
  unsigned port = 0;
  for (DWORD i = 0; i < size; ++i) {
    if (value[i] < L'0' || value[i] > L'9') return 0;
    port = port * 10 + value[i] - L'0';
  }
  return port >= 1024 && port < 65536 ? port : 0;
}

// Admission is established by the parent looking at the live Job. The
// original control pipe remains open until RunEngine has returned.
class Admission final {
 public:
  explicit Admission(Control& control) : control_(control) {}

  bool Current() const { return control_.Connected() && !failed_.load(); }

  bool Check(bool graphics) {
    auto& admitted = graphics ? graphics_ : network_;
    if (!Current()) return false;
    if (admitted.load()) return true;
    if (!CefCurrentlyOn(TID_UI) || !control_.Send(graphics ? "check gpu" : "check network"))
      return false;
    const auto start = GetTickCount64();
    while (GetTickCount64() - start < 3000) {
      char reply = control_.Poll();
      if (!reply) {
        Sleep(2);
        continue;
      }
      if (reply != (graphics ? 'G' : 'N')) break;
      admitted = true;
      return true;
    }
    failed_ = true;
    return false;
  }

 private:
  Control& control_;
  std::atomic<bool> network_{false}, graphics_{false}, failed_{false};
};

inline int RunSignedEngine(const CefMainArgs& args, void* sandbox, Control& control,
                           const std::wstring& root, bool relay) {
  using namespace tao_browser;
  Control session;
  const unsigned http = EnginePort(L"TAOMNI_CEF_QA_HTTP");
  const unsigned tls = EnginePort(L"TAOMNI_CEF_QA_TLS");
  const unsigned rejected = EnginePort(L"TAOMNI_CEF_QA_REJECT");
  const unsigned proxy = relay ? EnginePort(L"TAOMNI_CEF_QA_RELAY") : 0;
  if (!http || !tls || !rejected || (relay && !proxy) ||
      !session.Connect(true) || !session.UseForSession()) return 94;

  const std::array<std::string, 5> pages{
      "http://127.0.0.1:" + std::to_string(http) + "/plain",
      "https://localhost:" + std::to_string(tls) + "/secure",
      "https://127.0.0.1:" + std::to_string(rejected) + "/untrusted",
      "http://127.0.0.1:" + std::to_string(http) + "/closed",
      "http://taomni-dns.invalid:" + std::to_string(http) + "/dns"};
  Admission admission(control);
  EngineLease lease;
  lease.root_cache = root + L"\\profile";
  lease.network_startup = root + L"\\network-startup";
  lease.route.kind = relay ? Route::Kind::Relay : Route::Kind::Direct;
  lease.route.relay_port = static_cast<uint16_t>(proxy);
  lease.route.current = lease.qualified = [&] { return admission.Current() && session.Connected(); };
  lease.loopback_only = true;
  lease.compact_gpu_directory = true;
  lease.network = WindowsNetworkSandbox::StandardAppContainer;
  lease.network_verified = [&](WindowsNetworkSandbox policy) {
    return policy == WindowsNetworkSandbox::StandardAppContainer && admission.Check(false);
  };
  lease.angle = WindowsAngle::D3D11;
  lease.graphics_verified = [&](WindowsAngle backend) {
    return backend == WindowsAngle::D3D11 && admission.Check(true);
  };
  lease.child_launch = [&](Role role) {
    switch (role) {
      case Role::Network: return control.Send("launch network");
      case Role::Gpu: return control.Send("launch gpu");
      case Role::Renderer: return control.Send("launch renderer");
      case Role::Storage: return control.Send("launch storage");
      default: return false;
    }
  };
  lease.take = [&](uint32_t id, Services& services, std::string& url,
                   std::function<bool(uint64_t)>& revision) {
    if (id != 1 || !admission.Current()) return false;
    url = pages.front();
    revision = [](uint64_t value) { return value == 1; };
    services.current = [&] { return admission.Current(); };
    services.request = [&pages](const std::string& target, const std::string& method, bool, bool main) {
      return main && method == "GET" && std::find(pages.begin(), pages.end(), target) != pages.end();
    };
    services.navigation = [](uint64_t, const std::string&, bool, bool, bool) {};
    services.failure = [&](const std::string& kind) {
      if (kind != "navigation" || !control.Send("navigation failed")) std::_Exit(95);
    };
    services.closed = [&] { if (!control.Send("closed")) std::_Exit(96); };
    return true;
  };
  const int status = RunEngine(args, sandbox, std::move(lease));
  if (status != 0) return status;
  return control.Send("shutdown") ? 0 : 97;
}
}  // namespace qa
