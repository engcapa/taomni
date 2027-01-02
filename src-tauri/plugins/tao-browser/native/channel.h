#pragma once
#include "page.h"
#include <span>
#include <vector>

namespace tao_browser {

// A dedicated, authenticated stream belongs to a single page. Its native
// supervisor supplies the binding and validates current() on every callback.
// No owner IDs, endpoint addresses or tokens are accepted from page input.
struct Endpoint {
  std::function<bool(std::vector<uint8_t>)> send;
  std::function<void()> disconnect;
  std::function<bool(uint64_t)> revision_current;
};

class Channel final : public std::enable_shared_from_this<Channel> {
 public:
  // The supervisor must retain this object until OnBeforeClose. Attach and
  // receive run only on the CEF UI thread. Shutdown is terminal.
  static std::shared_ptr<Channel> Attach(std::shared_ptr<Context> context,
      Services services, Endpoint endpoint, std::string destination);
  bool Receive(std::span<const uint8_t> bytes);
  bool AwaitingDrain() const { return renderer_lost_ && !drained_; }
  bool Drain(uint32_t last);
  void Shutdown();
  bool Download(std::span<const uint8_t> body);

 private:
  explicit Channel(Endpoint endpoint) : endpoint_(std::move(endpoint)) {}
  bool Dispatch(CefRefPtr<CefDictionaryValue> input);
  bool DispatchSource(CefRefPtr<CefDictionaryValue> input);
  bool DispatchTool(CefRefPtr<CefDictionaryValue> input, int view);
  bool Emit(uint8_t kind, uint64_t frame, int width, int height,
            const void* data, size_t length);
  void Reject();
  Endpoint endpoint_;
  CefRefPtr<Page> page_;
  std::string initial_;
  std::string origin_;
  uint32_t sent_ = 0, received_ = 0, viewport_ = 0;
  int source_ = 0;
  int width_ = 0, height_ = 0, tool_flags_ = 0, last_request_ = 0;
  bool visible_ = false, focused_ = false, closed_ = false;
  bool renderer_lost_ = false, drained_ = false;
};
}  // namespace tao_browser
