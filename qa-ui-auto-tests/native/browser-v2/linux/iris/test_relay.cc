#include "relay.h"

#include <cstdlib>

namespace {
void expect(bool ok) {
  if (!ok) std::abort();
}
}  // namespace

int main() {
  qa::iris::Relay order;
  expect(!order.event("loaded-blank") && !order.command("H"));
  expect(order.event("bootstrap 158.0.7+g8900448+chromium-158.0.8127.108"));
  expect(!order.event("loaded-blank") && !order.event("launch unknown"));
  for (auto once : {"launch zygote", "launch network", "launch gpu", "launch storage", "created", "loaded-blank"}) {
    expect(order.event(once) && !order.event(once));
  }
  for (int i = 0; i < 3; ++i) {
    expect(!order.command("H") && !order.command("F") && order.event("launch renderer"));
  }
  auto extra = order;
  expect(!extra.event("launch renderer"));
  expect(!order.command("F") && !order.command("Q"));
  expect(order.command("H") && !order.command("F") && order.event("browser-locked"));
  expect(!order.event("blank") && !order.command("H") && order.command("F"));
  expect(order.event("frame-enabled") && !order.event("view-size 832 500"));
  expect(order.event("view-size 800 500") && order.event("blank"));
  for (auto expected : {"paint 832 500", "paint 800 500", "paint 832 500"}) {
    expect(!order.command("Q") && order.command("H") && !order.command("H"));
    expect(!order.event("heartbeat") && !order.event("paint 1 1") && order.event(expected));
    expect(order.event("heartbeat"));
  }
  expect(!order.command("H") && order.command("Q") && !order.event("shutdown"));
  expect(order.event("closed") && !order.finished() && order.event("shutdown"));
  expect(order.finished() && !order.command("Q") && !order.event("shutdown"));
}
