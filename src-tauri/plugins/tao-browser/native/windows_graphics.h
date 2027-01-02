#pragma once

#include <atomic>
#include <functional>
#include <string_view>
#include <utility>

namespace tao_browser {

// A launch owner selects one path for the entire process lifetime. The
// standard AppContainer comparison cannot qualify the LPAC configuration.
enum class WindowsAngle { D3D11, D3D11On12 };

constexpr const char* WindowsBackend(WindowsAngle angle) {
  switch (angle) {
    case WindowsAngle::D3D11: return "d3d11";
    case WindowsAngle::D3D11On12: return "d3d11on12";
  }
  return nullptr;
}

constexpr bool WindowsAngleSupported(int api, WindowsAngle angle, bool standard) {
  if (standard && api != 15800) return false;
  if (angle == WindowsAngle::D3D11) return api == 15600 || api == 15800;
  return angle == WindowsAngle::D3D11On12 && standard;
}

// Only installed, independently supervised sessions may select system
// software rendering. LPAC and hardware qualification never opt in.
constexpr bool WindowsSystemFallback(int api, WindowsAngle angle, bool standard,
                                     bool ordinary, bool diagnostic) {
  return api == 15800 && standard && angle == WindowsAngle::D3D11 &&
         (ordinary != diagnostic);
}

// Chromium 158 SetSoftwareWebGLCommandLineSwitches uses this exact value.
// An explicit hardware ANGLE request prevents its automatic substitution.
inline constexpr char kWindowsWarpWebGL[] = "d3d11-warp-webgl";

// Check launch intent before the broker runs. The owner still has to check
// the real child, its module set, device activity and sandbox independently.
class WindowsGpuLaunch {
 public:
  explicit WindowsGpuLaunch(WindowsAngle expected, bool software = false)
      : expected_(expected), software_(software) {}

  const char* Backend() const {
    if (!software_) return WindowsBackend(expected_);
    return expected_ == WindowsAngle::D3D11 ? kWindowsWarpWebGL : nullptr;
  }

  bool Begin(std::string_view gl, std::string_view backend, bool disabled) {
    const auto* name = Backend();
    if (disabled || !name || gl != "angle" || backend != name) return false;
    return !started_.exchange(true);
  }

  // Chromium appends the effective use-gl *after* the embedder callback.
  // The owner must have selected an explicit browser backend, and any
  // already-present child switch must agree. Empty explicit values fail.
  // WithGpuVerification independently checks the launched child before use.
  bool BeginIntent(std::string_view gl, std::string_view backend, bool disabled,
                   bool has_gl, std::string_view child_gl,
                   bool has_backend, std::string_view child_backend) {
    if ((has_gl && gl != child_gl) || (has_backend && backend != child_backend))
      return false;
    return Begin(gl, backend, disabled);
  }

  bool Started() const { return started_.load(); }

 private:
  const WindowsAngle expected_;
  const bool software_;
  std::atomic<bool> started_{false};
};

inline std::function<bool()> WithGpuVerification(std::function<bool()> authorized,
                                                  WindowsAngle angle,
                                                  std::function<bool(WindowsAngle)> verified) {
  return [current = std::move(authorized), angle, check = std::move(verified)] {
    return current && current() && check && check(angle);
  };
}

}  // namespace tao_browser
