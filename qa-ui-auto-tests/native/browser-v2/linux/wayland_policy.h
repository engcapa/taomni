// Fixed display routes for the two isolated Linux QA environments.
#pragma once

#include <algorithm>
#include <string_view>

namespace qa {
enum class Display { Invalid, X11, Wayland };

inline Display display(const char* x11, const char* authority, const char* wayland,
                       const char* socket, const char* session, const char* backend) {
  if (socket) return Display::Invalid;
  if (wayland) {
    if (!x11 && !authority && std::string_view(wayland) == "/run/bv2-wayland" &&
        session && std::string_view(session) == "wayland" &&
        backend && std::string_view(backend) == "wayland") {
      return Display::Wayland;
    }
    return Display::Invalid;
  }
  if (!x11 || !authority || std::string_view(authority) != "/etc/qa-xauth" || session || backend) {
    return Display::Invalid;
  }
  std::string_view value(x11);
  if (value.size() < 3 || value.size() > 6 || value[0] != ':' || value[1] == '0' ||
      !std::all_of(value.begin() + 1, value.end(), [](char c) { return c >= '0' && c <= '9'; })) {
    return Display::Invalid;
  }
  return Display::X11;
}

// One Views window on the CEF UI thread. No user or compositor close may
// satisfy the supervisor's acknowledgement without its explicit close request.
class WindowLifetime {
 public:
  bool created() { return transition(Stage::New, Stage::Open); }
  bool request() { return transition(Stage::Open, Stage::Requested); }
  bool closing() { return transition(Stage::Requested, Stage::Closing); }
  bool destroyed() { return transition(Stage::Closing, Stage::Destroyed); }
  bool complete() const { return stage_ == Stage::Destroyed; }
  bool requested() const { return stage_ == Stage::Requested; }
  bool valid() const { return stage_ != Stage::Invalid; }

 private:
  enum class Stage { New, Open, Requested, Closing, Destroyed, Invalid };
  Stage stage_ = Stage::New;

  bool transition(Stage from, Stage to) {
    stage_ = stage_ == from ? to : Stage::Invalid;
    return valid();
  }
};
}  // namespace qa
