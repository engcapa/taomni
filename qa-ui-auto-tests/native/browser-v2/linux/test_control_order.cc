#include "control_order.h"
#include "direct_service.h"

#include <cassert>

namespace {
constexpr char kPong[] = "pong/010101000000010000";

qa::ControlOrder ready(int replies) {
  qa::ControlOrder order;
  assert(order.event("initialized"));
  assert(order.event("blank"));
  for (int i = 0; i < replies; ++i) {
    assert(order.command("ping"));
    assert(order.event(kPong));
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

void messages() {
  using qa::Intent;
  using namespace qa::roles;
  assert(!installed_images());
  auto parse = [](std::initializer_list<const char*> args) {
    return entry(int(args.size()), args.begin());
  };
  assert(parse({"client"}) == Entry::Browser);
  assert(parse({"client", "--type=zygote"}) == Entry::Zygote);
  assert(parse({"client", "--type=zygote", "--no-zygote-sandbox"}) == Entry::Denied);
  assert(parse({"client", "--type=gpu-process", "--gpu-sandbox-start-early"}) == Entry::Gpu);
  assert(parse({"client", "--type=gpu-process", "--type=zygote"}) == Entry::Denied);
  assert(parse({"client", "--type=gpu-process", "-type=utility"}) == Entry::Denied);
  assert(parse({"client", "--type=renderer"}) == Entry::Denied);
  assert(parse({"client", "--type=utility", "--utility-sub-type=network.mojom.NetworkService",
                "--service-sandbox-type=network"}) == Entry::Network);
  assert(parse({"client", "--type=utility", "--utility-sub-type=network.mojom.NetworkService",
                "--service-sandbox-type=utility"}) == Entry::Denied);
  assert(parse({"client", "--type=utility", "--utility-sub-type=storage.mojom.StorageService",
                "--service-sandbox-type=network"}) == Entry::Denied);
  assert(parse({"client", "--type=utility", "--utility-sub-type=network.mojom.NetworkService",
                "--service-sandbox-type=network", "--service-sandbox-type=none"}) == Entry::Denied);
  assert(identity_mapping(1000) == "1000 1000 1\n");
  assert(allowed_argument("--no-unsandboxed-zygote"));
  assert(allowed_argument("--type=zygote"));
  assert(allowed_argument("--gpu-sandbox-failures-fatal=yes"));
  assert(allowed_argument("--service-sandbox-type=network"));
  assert(allowed_argument("--disable-gpu-memory-buffer-video-frames"));
  for (const auto& name : kForbidden) {
    assert(!allowed_argument("--" + std::string(name)));
    assert(!allowed_argument("-" + std::string(name) + "=yes"));
  }
  for (const auto* bad : {"--no-unsandboxed-zygote=no", "--service-sandbox-type=none",
                          "--gpu-sandbox-failures-fatal=no", "--gpu-sandbox-start-early=no"}) {
    assert(!allowed_argument(bad));
  }
  assert(qa::intent("renderer", "", "") == Intent::Renderer);
  assert(qa::intent("gpu-process", "", "") == Intent::GPU);
  assert(qa::intent("utility", "network.mojom.NetworkService", "network") == Intent::Network);
  assert(qa::intent("utility", "network.mojom.NetworkService", "utility") == Intent::Unsafe);
  assert(qa::intent("utility", "storage.mojom.StorageService", "none") == Intent::Unsafe);
  assert(qa::intent("utility", "storage.mojom.StorageService", "utility") == Intent::Storage);
  assert(qa::intent("utility", "audio.mojom.AudioService", "audio") == Intent::Audio);
  assert(qa::intent("utility", "data_decoder.mojom.DataDecoderService", "service") == Intent::Decoder);
  assert(qa::intent("zygote", "", "") == Intent::Zygote);
  assert(qa::intent("renderer", "unexpected", "") == Intent::Other);
  assert(qa::intent("utility", "arbitrary", "network") == Intent::Other);
  qa::LaunchCounts counts;
  for (auto key : {Intent::Renderer, Intent::GPU, Intent::Network, Intent::Zygote}) counts.record(key, false);
  assert(counts.report() == kPong);

  for (const char* malformed : {"pong", "pong/", "pong/0101010000000000",
                                "pong/01010100000000000A", "pong/0101010000000000000",
                                "pong/000101000000000000"}) {
    auto next = ready(1);
    assert(next.command("ping"));
    assert(!next.event(malformed));
    invalid(next);
  }

  for (const auto& denied : {"pong/010101000000010100", "pong/010101000000010001",
                            "pong/ff0101000000010000", "pong/010101000000020000",
                            "pong/010102000000010000"}) {
    auto next = ready(2);
    assert(next.command("ping"));
    assert(next.event(denied));
    auto finish = next;
    assert(!next.command("fixture"));
    invalid(next);
    close(finish);
  }

  for (const auto& absent : {"pong/010101000000000000", "pong/010100000000010000",
                             "pong/000101000000010000", "pong/010001000000010000"}) {
    qa::ReportedLaunches report;
    assert(report.accept(absent) && report.refused());
  }
  counts.record(Intent::GPU, true);
  assert(counts.report() == "pong/010201000000010001");
  qa::ReportedLaunches reports;
  assert(reports.accept(counts.report()));
  assert(reports.refused());
  assert(!reports.accept(kPong));
  for (int i = 0; i <= 255; ++i) counts.record(Intent::Renderer, false);
  assert(counts.report() == "pong/ff0201000000010001");
  assert(reports.accept(counts.report()) && reports.refused());
}

}  // namespace

int main() {
  messages();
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
  assert(complete.event(kPong));
  close(complete);

  qa::ControlOrder unsolicited;
  assert(!unsolicited.event("blank"));
  invalid(unsolicited);
  auto duplicate = ready(2);
  assert(!duplicate.event("initialized"));
  invalid(duplicate);
  auto unsolicited_pong = ready(2);
  assert(!unsolicited_pong.event(kPong));
  invalid(unsolicited_pong);
  auto overlap = ready(1);
  assert(overlap.command("ping"));
  assert(!overlap.command("ping"));
  assert(!overlap.event(kPong));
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
