// Use the same protocol and compiler options as the isolated C control.
#include "wayland_policy.h"

#include <cassert>

int main() {
  using qa::Display;
  using qa::display;
  constexpr auto wayland = "/run/bv2-wayland";
  constexpr auto auth = "/etc/qa-xauth";
  assert(display(":95", auth, nullptr, nullptr, nullptr, nullptr) == Display::X11);
  assert(display(":15000", auth, nullptr, nullptr, nullptr, nullptr) == Display::X11);
  for (auto wrong : {"remote:95", ":0", ":01", ":1", ":999999", ":12.1", ":1f"}) {
    assert(display(wrong, auth, nullptr, nullptr, nullptr, nullptr) == Display::Invalid);
  }
  assert(display(nullptr, nullptr, wayland, nullptr, "wayland", "wayland") == Display::Wayland);
  assert(display(nullptr, nullptr, wayland, "5", "wayland", "wayland") == Display::Invalid);
  assert(display(":95", auth, nullptr, "5", nullptr, nullptr) == Display::Invalid);
  assert(display(":95", auth, wayland, nullptr, "wayland", "wayland") == Display::Invalid);
  assert(display(nullptr, auth, wayland, nullptr, "wayland", "wayland") == Display::Invalid);
  assert(display("", nullptr, wayland, nullptr, "wayland", "wayland") == Display::Invalid);
  assert(display(nullptr, nullptr, "wayland-0", nullptr, "wayland", "wayland") == Display::Invalid);
  assert(display(nullptr, nullptr, wayland, nullptr, "x11", "wayland") == Display::Invalid);
  assert(display(nullptr, nullptr, wayland, nullptr, "wayland", "x11") == Display::Invalid);
  assert(display(nullptr, nullptr, nullptr, nullptr, nullptr, nullptr) == Display::Invalid);

  static_assert(qa::covers_window(800, 500, 0, 0, 800, 500));
  static_assert(!qa::covers_window(800, 500, 1, 0, 800, 500));
  static_assert(!qa::covers_window(800, 500, 0, 30, 800, 470));
  static_assert(!qa::covers_window(800, 500, 0, 0, 798, 500));
  static_assert(!qa::covers_window(801, 500, 0, 0, 801, 500));
  static_assert(!qa::covers_window(1600, 1000, 0, 0, 1600, 1000));

  qa::WindowLifetime lifetime;
  assert(!lifetime.complete());
  assert(lifetime.created());
  assert(lifetime.request());
  assert(!lifetime.complete());
  assert(lifetime.closing());
  assert(!lifetime.complete());
  assert(lifetime.destroyed());
  assert(lifetime.complete());
  // A duplicate or reordered callback invalidates the whole observation.
  assert(!lifetime.destroyed());
  assert(!lifetime.complete());
  qa::WindowLifetime early;
  assert(early.created());
  assert(!early.closing());
  assert(!early.request());
  assert(!early.complete());
  qa::WindowLifetime skipped;
  assert(skipped.created() && skipped.request());
  assert(!skipped.destroyed());
  assert(!skipped.complete());
  qa::WindowLifetime duplicate;
  assert(duplicate.created());
  assert(!duplicate.created());
  assert(!duplicate.request());
}
