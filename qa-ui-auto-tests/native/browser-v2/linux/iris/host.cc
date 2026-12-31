// CEF-free supervisor for the fixed Linux Iris blank-only diagnostic.
#include "../direct_service.h"
#include "../supervised_child.h"
#include "browser_lock.h"
#include "relay.h"

#include <cstdio>

namespace {
using Clock = std::chrono::steady_clock;

int run() {
  qa::Channel owner(qa::inherited_socket(qa::kHost), getppid());
  owner.connect_iris("host");
  qa::check(qa::roles::single_thread() && qa::roles::unprivileged() &&
            qa::roles::installed_images(qa::kHost) &&
            qa::roles::display_scope() == qa::roles::DisplayScope::Ordinary &&
            !qa::roles::display_marker("/opt/taomni-windowless-blank") &&
            !qa::roles::display_marker("/opt/taomni-cpu-view-blank") &&
            qa::roles::display_marker("/opt/taomni-iris-host"));
  qa::Child child;
  try {
    auto client = child.connect();
    client.accept_iris();
    qa::check(qa::iris::browser::lock());
    owner.send("engine");
    qa::iris::Relay order;
    constexpr auto idle = std::chrono::milliseconds(qa::kIdleMs);
    auto deadline = Clock::now() + idle;
    while (Clock::now() < deadline) {
      if (owner.readable(5)) {
        const auto command = owner.receive(0);
        qa::check(order.command(command));
        client.send(command);
        deadline = Clock::now() + idle;
      }
      if (!client.readable(5)) continue;
      const auto event = client.receive(0);
      qa::check(order.event(event));
      if (order.finished()) {
        qa::check(child.wait_exit() == 0);
        client.expect_iris_eof();
        owner.send(event);
        return 0;
      }
      owner.send(event);
    }
  } catch (...) {
    // Closing the inner endpoint requests a failing shutdown. A clean
    // child exit alone can never acknowledge a refused or abandoned run.
  }
  return child.wait_exit() == 82 ? 82 : 120;
}
}  // namespace

int main(int argc, char**) {
  try {
    qa::check(argc == 1 && qa::roles::installed_images(qa::kHost));
    return run();
  } catch (...) {
    std::fputs("CEF Iris supervisor refused the session\n", stderr);
    return 120;
  }
}
