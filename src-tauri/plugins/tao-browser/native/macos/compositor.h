#pragma once

#include <charconv>
#include <string_view>
#if defined(__APPLE__) && defined(__x86_64__)
#include <sys/sysctl.h>
#endif

namespace tao_browser::macos {
// CEF 158 pins ANGLE 5325970247c1, apple_platform_utils.mm. Select CPU
// composition only for hardware that fails the model test before display
// creation. Unknown models or errors must not hide a Metal launch failure.
inline bool BelowMetalFloor(std::string_view model) {
  const auto digits = model.find_first_of("0123456789");
  if (digits == model.npos) return false;
  const auto family = model.substr(0, digits);
  model.remove_prefix(digits);
  const auto comma = model.find(',');
  if (comma == model.npos) return false;
  const auto positive = [](std::string_view value, unsigned& out) {
    if (value.empty() || value.front() == '0') return false;
    auto end = value.data() + value.size();
    const auto result = std::from_chars(value.data(), end, out);
    return result.ec == std::errc{} && result.ptr == end && out > 0;
  };
  unsigned major = 0, minor = 0;
  if (!positive(model.substr(0, comma), major) || !positive(model.substr(comma + 1), minor))
    return false;
  // The minimum minor version is 1 for every known family.
  if (family == "MacBookAir" || family == "Macmini") return major < 8;
  if (family == "MacBookPro") return major < 13;
  if (family == "MacBook") return major < 9;
  return family == "iMac" && major < 17;
}

inline bool NeedsCpuCompositor() {
#if defined(__APPLE__) && defined(__x86_64__)
  char model[64]{};
  size_t length = sizeof(model);
  if (sysctlbyname("hw.model", model, &length, nullptr, 0) == 0 &&
      length > 1 && length <= sizeof(model) && model[length - 1] == '\0')
    return BelowMetalFloor({model, length - 1});
#endif
  return false;
}

template <class Command>
void ConfigureCompositor(Command& args, bool cpu, bool ordinary) {
  if (!cpu) {
    args.AppendSwitchWithValue("use-gl", "angle");
    args.AppendSwitchWithValue("use-angle", "metal");
    return;
  }
  // Keep the separate, signed GPU helper and its normal launch vetoes.
  // Restricted pages already disable both WebGL versions in the engine.
  if (ordinary) {
    args.AppendSwitch("disable-webgl");
    args.AppendSwitch("disable-webgl2");
  }
  args.AppendSwitchWithValue("use-gl", "disabled");
  args.AppendSwitch("disable-3d-apis");
  args.AppendSwitch("disable-gpu-compositing");
  args.AppendSwitch("disable-gpu-rasterization");
}
}  // namespace tao_browser::macos
