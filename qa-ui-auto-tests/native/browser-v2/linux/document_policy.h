// Shared between the CEF UI and IO threads. There is no URL supplied by
// the controller. The one fixed string is published once, after admission.
#pragma once

#include <algorithm>
#include <atomic>
#include <string>
#include <string_view>

namespace qa {
class DocumentPolicy {
 public:
  void initialized() { initialized_ = true; }
  void bound() { bound_ = true; }
  bool reject() { return !rejected_.exchange(true); }

  bool ready() const { return initialized_ && bound_ && !rejected_; }

  // Only the UI thread publishes. Once visible, the string never changes.
  bool publish(std::string_view url) {
    constexpr std::string_view prefix = "data:text/html;base64,";
    if (!ready() || published_ || !url.starts_with(prefix) ||
        url.size() <= prefix.size() || url.size() > 4096) return false;
    fixture_.assign(url);
    published_ = true;
    return ready();
  }

  template <typename Character>
  bool matches(std::basic_string_view<Character> url) const {
    const std::string_view expected = published_ ? std::string_view(fixture_) : "about:blank";
    return !rejected_ && expected.size() == url.size() &&
           std::equal(expected.begin(), expected.end(), url.begin());
  }

  template <typename Character>
  bool allows(std::basic_string_view<Character> url, bool main_frame, bool navigation,
              bool download, bool plain_get) const {
    return main_frame && navigation && !download && plain_get && matches(url);
  }

 private:
  std::atomic_bool initialized_{false};
  std::atomic_bool bound_{false};
  std::atomic_bool rejected_{false};
  std::atomic_bool published_{false};
  std::string fixture_;
};
}  // namespace qa
