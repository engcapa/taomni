// First Linux layout: the authenticated small host has no dependency on CEF.
#include "channel.h"
#include "control_order.h"
#include "role_policy.h"
#include "supervised_child.h"

#include <chrono>
#include <cstdio>

namespace {
using Clock = std::chrono::steady_clock;

void run(qa::roles::DisplayScope scope) {
  const bool blank_only = scope == qa::roles::DisplayScope::HostedBlank;
  int control = qa::inherited_socket(qa::kHost);
  qa::Channel owner(control, getppid());
  if (blank_only) owner.connect_hosted_display("host");
  else qa::check(!owner.connect_to_owner("host"));
  qa::check(qa::roles::installed_images(qa::kHost) && qa::roles::display_scope() == scope);
  qa::Child child;
  auto client = child.connect();
  client.accept_client(blank_only);
  owner.send("engine");
  auto until = Clock::now() + std::chrono::milliseconds(qa::kIdleMs);
  qa::ControlOrder order(blank_only);
  while (Clock::now() < until) {
    if (!order.closing() && owner.readable(10)) {
      auto command = owner.receive(0);
      qa::check(order.command(command));
      until = Clock::now() + std::chrono::milliseconds(qa::kIdleMs);
      client.send(command);
    }
    if (!client.readable(10)) continue;
    auto event = client.receive(0);
    qa::check(order.event(event));
    if (order.stopped()) {
      qa::check(child.wait_exit() == 0);
      owner.send(event);
      return;
    }
    owner.send(event);
  }
  qa::check(false);
}
}  // namespace

int main(int argc, char**) {
  try {
    qa::check(argc == 1 && qa::roles::installed_images(qa::kHost));
    auto scope = qa::roles::display_scope();
    qa::check(scope != qa::roles::DisplayScope::DirectBlank);
    run(scope);
    return 0;
  } catch (...) {
    std::fputs("CEF QA supervisor refused the session\n", stderr);
    return 120;
  }
}
