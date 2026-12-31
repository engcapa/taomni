#pragma once

#include <chrono>
#include <cstddef>
#include <functional>
#include <string_view>
#include <utility>

namespace tao_browser {

// All calls run on the CEF UI thread. The delayed task and the network
// reply can arrive in either order. Neither may admit a session twice.
class WindowsReadiness {
 public:
  using Clock = std::chrono::steady_clock;
  using Done = std::function<void(bool)>;
  static constexpr std::chrono::milliseconds kLimit{3000};

  explicit WindowsReadiness(Done done, Clock::time_point start = Clock::now())
      : done_(std::move(done)), deadline_(start + kLimit) {}
  WindowsReadiness(const WindowsReadiness&) = delete;
  WindowsReadiness& operator=(const WindowsReadiness&) = delete;

  void Reply(bool success, size_t count, std::string_view address,
             Clock::time_point now = Clock::now()) {
    Finish(success && count == 1 && address == "127.0.0.1" && now < deadline_);
  }

  void Fail() { Finish(false); }
  void Cancel() { done_ = nullptr; }

 private:
  void Finish(bool accepted) {
    auto done = std::exchange(done_, nullptr);
    if (done) done(accepted);
  }

  Done done_;
  const Clock::time_point deadline_;
};

}  // namespace tao_browser
