#include "windows_readiness.h"

#include <chrono>
#include <string_view>

int main() {
  using namespace std::chrono_literals;
  using Check = tao_browser::WindowsReadiness;
  constexpr Check::Clock::time_point start{};
  auto verify = [=](bool ok, size_t count, std::string_view address,
                    Check::Clock::duration elapsed, bool expected) {
    int replies = 0;
    bool admitted = false;
    Check check([&](bool value) { ++replies; admitted = value; }, start);
    check.Reply(ok, count, address, start + elapsed);
    check.Reply(true, 1, "127.0.0.1", start + 2s);
    check.Fail();
    return replies == 1 && admitted == expected;
  };
  if (!verify(true, 1, "127.0.0.1", Check::kLimit - 1ms, true) ||
      !verify(true, 1, "127.0.0.1", Check::kLimit, false) ||
      !verify(false, 1, "127.0.0.1", 5ms, false) ||
      !verify(true, 0, "", 1ms, false) ||
      !verify(true, 2, "127.0.0.1", 1ms, false) ||
      !verify(true, 1, "127.0.0.2", 5ms, false)) return 1;

  int callbacks = 0;
  Check timeout([&](bool accepted) { callbacks += accepted ? 10 : 1; }, start);
  timeout.Fail();
  timeout.Reply(true, 1, "127.0.0.1", start + 5s);
  if (callbacks != 1) return 2;

  Check disposed([&](bool) { ++callbacks; }, start);
  disposed.Cancel();
  disposed.Reply(true, 1, "127.0.0.1", start + 50ms);
  disposed.Fail();
  return callbacks == 1 ? 0 : 3;
}
