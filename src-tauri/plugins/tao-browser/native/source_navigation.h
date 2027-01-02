#pragma once
#include <atomic>
#include <string_view>

namespace tao_browser {
// No switch from a blank document and no external fallback. A source reader
// owns one in-memory main-frame GET in its own nonpersistent browser.
inline constexpr char kSourceUrl[] = "https://tao-source.invalid/text";
inline bool SourceDocument(std::string_view method, std::string_view url) {
  return method == "GET" && url == kSourceUrl;
}

class SourceNavigation {
 public:
  bool Bind(int browser, bool private_context) {
    int empty = 0;
    return private_context && browser > 0 && state_.compare_exchange_strong(empty, browser);
  }
  bool Pending(int browser) const {
    return browser > 0 && state_.load() == browser;
  }
  bool Consume(int browser) {
    return browser > 0 && state_.compare_exchange_strong(browser, -1);
  }
  bool Served() const { return state_.load() == -1; }

 private:
  // UI authorizes one browser. Only that browser's IO callback can take
  // the body, and neither a duplicate navigation nor a retry can rearm it.
  std::atomic<int> state_{0};
};
}  // namespace tao_browser
