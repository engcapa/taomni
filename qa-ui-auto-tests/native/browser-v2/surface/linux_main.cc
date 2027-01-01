#if defined(TAO_BLANK_ONLY) && defined(TAO_LINUX_FIXED_TREE)
#include "../linux/retire_zygote.h"
#endif
#if defined(TAO_LINUX_IRIS)
#if !defined(TAO_LINUX_FIXED_TREE) || !defined(TAO_BLANK_ONLY) || defined(TAO_CPU_BLANK)
#error "Iris comparison requires the Linux fixed hardware blank target"
#endif
#include "../linux/iris_display.h"
#include "../linux/iris/broker_lock.h"
#endif
#include "../linux/service_guard.h"
#include "../windowless/fork_policy.h"

#include "include/cef_app.h"
#include "include/cef_version.h"
#include <array>

int RunSurface(CefMainArgs& args);

namespace {
using qa::roles::Entry;
#ifndef TAO_CPU_BLANK
#ifdef TAO_LINUX_IRIS
constexpr auto kAngle = "--use-angle=gl-egl";
#else
constexpr auto kAngle = "--use-angle=gl";
#endif
#endif

// Independent hardware comparison. It has its own signed entry point.
// The existing blank CPU / SwiftShader clients keep their original policies.
Entry Classify(int argc, char** argv) {
  if (argc == 1) return Entry::Browser;
  std::string_view role, sandbox, service, angle, gl, fatal;
  for (int i = 1; i < argc; ++i) {
    const std::string_view value(argv[i]);
#ifdef TAO_CPU_BLANK
    if (value == "--use-gl=disabled") {
      if (!gl.empty()) return Entry::Denied;
      gl = "disabled";
      continue;
    }
    if (value == "--disable-gpu-compositing" || value == "--disable-gpu-rasterization") continue;
    if (value.starts_with("--use-gl") || value.starts_with("-use-gl")) return Entry::Denied;
#else
    if (value == kAngle) {
      if (!angle.empty()) return Entry::Denied;
      angle = value;
      continue;
    }
#endif
    if (!qa::roles::allowed_argument(value) || value.starts_with("-use-angle") ||
        value.starts_with("--use-angle") || value.starts_with("--disable-gpu-compositing") ||
        value.starts_with("--disable-gpu-rasterization")) return Entry::Denied;
    auto pos = value.find('=');
    auto key = value.substr(0, pos);
    std::string_view* field = nullptr;
    if (key == "--type") field = &role;
    else if (key == "--service-sandbox-type") field = &sandbox;
    else if (key == "--utility-sub-type") field = &service;
    else if (key == "--use-gl") field = &gl;
    else if (key == "--gpu-sandbox-failures-fatal") field = &fatal;
    else if (key == "-type" || key == "-service-sandbox-type" || key == "-utility-sub-type" ||
             key == "-use-gl" || key == "-gpu-sandbox-failures-fatal") return Entry::Denied;
    if (field) {
      if (!field->empty() || pos == value.npos || pos + 1 == value.size()) return Entry::Denied;
      *field = value.substr(pos + 1);
    }
  }
  if (role == "utility" && sandbox == "network" && service == "network.mojom.NetworkService" &&
      fatal.empty()) return Entry::Network;
  if (!service.empty() || !sandbox.empty()) return Entry::Denied;
  if (role == "zygote" && fatal.empty()) return Entry::Zygote;
#ifdef TAO_CPU_BLANK
  if (role == "gpu-process" && gl == "disabled" && angle.empty() && fatal == "yes") return Entry::Gpu;
#else
  if (role == "gpu-process" && gl == "angle" && angle == kAngle && fatal == "yes") return Entry::Gpu;
#endif
  return Entry::Denied;
}
}  // namespace

int main(int argc, char** argv) {
  using namespace qa;
  try {
    check(roles::installed_images() && roles::display_scope() == roles::DisplayScope::Ordinary &&
          !roles::display_marker("/opt/taomni-windowless-blank") &&
          !roles::display_marker("/opt/taomni-cpu-view-blank"));
    auto role = Classify(argc, argv);
    check(role != Entry::Denied);
    CefMainArgs args(argc, argv);
    if (role != Entry::Browser) {
      check(!getenv(kControl));
      if (role == Entry::Zygote) {
        check(roles::unprivileged() && roles::single_thread() && windowless::fork_policy::install());
#if defined(TAO_BLANK_ONLY) && defined(TAO_LINUX_FIXED_TREE)
        check(retire::arm());
#endif
      } else {
        check(scope::service() && windowless::fork_policy::install<windowless::fork_policy::Scope::Service>());
#ifdef TAO_LINUX_IRIS
        if (role == Entry::Gpu) check(iris::prepare());
        check(iris::broker::arm(role == Entry::Network));
#endif
      }
      const int status = CefExecuteProcess(args, nullptr, nullptr);
      return status < 0 ? 123 : status;
    }
    check(roles::unprivileged() && !getenv("DISPLAY") && !getenv("WAYLAND_DISPLAY") &&
          !getenv("WAYLAND_SOCKET") && !getenv("XAUTHORITY") && CefExecuteProcess(args, nullptr, nullptr) < 0);
    return RunSurface(args);
  } catch (...) {
    _exit(119);
  }
}
