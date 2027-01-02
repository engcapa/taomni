#pragma once
#include "include/cef_browser.h"
#include "include/cef_task.h"
#include <cstdint>
#include <functional>
#include <string>

namespace tao_browser {

// Tool protocol v1 is negotiated on the existing authenticated surface.
// Never accept a browser identifier, document URL or DevTools protocol method.
constexpr int kToolVersion = 1;
constexpr int kDevTools = 1, kSource = 2, kDevices = 4, kPrivate = 8;
enum class Tool { Show, Toggle, Close, Inspect, Source };
enum class ToolState : int {
  Opening = 1, Open, Closing, Closed, Unavailable, Stale, Busy, InvalidPoint,
  Reading, Original, Snapshot, NotRetained, TooLarge, Incomplete, Encoding,
  Unsupported, Empty, Timeout, SourceClosed, SourceFailed
};
struct ToolRequest {
  Tool action;
  int request;
  int document;
  CefPoint point;
  int frame = 0;
};
using ToolReply = std::function<void(ToolState, int, int)>;
using Capabilities = std::function<void(int, int)>;

class UiAction final : public CefTask {
 public:
  explicit UiAction(std::function<void()> run) : run_(std::move(run)) {}
  void Execute() override { run_(); }

 private:
  std::function<void()> run_;
  IMPLEMENT_REFCOUNTING(UiAction);
};
}  // namespace tao_browser
