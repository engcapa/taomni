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

// Check launch intent before the broker runs. The owner still has to check
// the real child, its module set, device activity and sandbox independently.
class WindowsGpuLaunch {
 public:
  explicit WindowsGpuLaunch(WindowsAngle expected) : expected_(expected) {}

  bool Begin(std::string_view gl, std::string_view backend, bool disabled) {
    const auto* name = WindowsBackend(expected_);
    if (disabled || !name || gl != "angle" || backend != name) return false;
    return !started_.exchange(true);
  }

  bool Started() const { return started_.load(); }

 private:
  const WindowsAngle expected_;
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
