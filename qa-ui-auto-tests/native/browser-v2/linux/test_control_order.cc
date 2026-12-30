#include "control_order.h"

#include <cassert>

namespace {
qa::ControlOrder ready(int replies) {
  qa::ControlOrder order;
  assert(order.event("initialized"));
  assert(order.event("blank"));
  for (int i = 0; i < replies; ++i) {
    assert(order.command("ping"));
    assert(order.event("pong"));
  }
  return order;
}

void close(qa::ControlOrder order) {
  assert(order.command("close"));
  assert(order.closing());
  assert(order.event("stopped"));
  assert(order.stopped());
  assert(!order.event("stopped"));
  assert(!order.stopped());
}

void invalid(qa::ControlOrder& order) {
  assert(!order.event("initialized"));
  assert(!order.event("blank"));
  assert(!order.command("close"));
  assert(!order.event("stopped"));
  assert(!order.stopped());
}
}  // namespace

int main() {
  for (int replies = 0; replies <= 3; ++replies) {
    close(ready(replies));
    auto early = ready(replies);
    if (replies < 3) {
      assert(!early.command("fixture"));
      invalid(early);
    } else {
      assert(!early.command("ping"));
      invalid(early);
    }
  }

  auto complete = ready(3);
  assert(complete.command("fixture"));
  assert(complete.event("script"));
  assert(complete.command("ping"));
  assert(complete.event("pong"));
  close(complete);

  qa::ControlOrder unsolicited;
  assert(!unsolicited.event("blank"));
  invalid(unsolicited);
  auto duplicate = ready(2);
  assert(!duplicate.event("initialized"));
  invalid(duplicate);
  auto unsolicited_pong = ready(2);
  assert(!unsolicited_pong.event("pong"));
  invalid(unsolicited_pong);
  auto overlap = ready(1);
  assert(overlap.command("ping"));
  assert(!overlap.command("ping"));
  assert(!overlap.event("pong"));
  invalid(overlap);
  auto pending = ready(2);
  assert(pending.command("ping"));
  assert(!pending.command("fixture"));
  invalid(pending);
  auto unexpected_script = ready(3);
  assert(!unexpected_script.event("script"));
  invalid(unexpected_script);
  auto again = ready(3);
  assert(again.command("fixture"));
  assert(!again.command("fixture"));
  invalid(again);
  auto no_confirmation = ready(3);
  assert(no_confirmation.command("fixture"));
  assert(no_confirmation.event("script"));
  assert(!no_confirmation.command("close"));
  invalid(no_confirmation);
  auto arbitrary = ready(3);
  assert(!arbitrary.command("https://example.invalid"));
  invalid(arbitrary);
  auto late = ready(3);
  assert(late.command("close"));
  assert(!late.command("fixture"));
  invalid(late);
}
