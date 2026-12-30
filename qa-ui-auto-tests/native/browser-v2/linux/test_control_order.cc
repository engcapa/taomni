#include "control_order.h"
#include "direct_service.h"
#include "document_policy.h"

#include <cassert>

namespace {
constexpr char kPong[] = "pong/010101000000010000g";

qa::ControlOrder ready(int replies, bool blank_only = false) {
  qa::ControlOrder order(blank_only);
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
  using namespace std::string_view_literals;
  qa::DocumentPolicy docs;
  constexpr auto blank = "about:blank"sv;
  constexpr auto fixture = "data:text/html;base64,QQ=="sv;
  assert(!docs.ready());
  assert(!docs.publish(fixture));
  docs.initialized();
  assert(!docs.ready());
  docs.bound();
  assert(docs.ready());
  assert(docs.allows(blank, true, true, false, true));
  assert(!docs.allows(blank, false, true, false, true));
  assert(!docs.allows(blank, true, false, false, true));
  assert(!docs.allows(blank, true, true, true, true));
  assert(!docs.allows(blank, true, true, false, false));
  assert(!docs.matches(fixture));
  assert(!docs.matches("https://example.invalid"sv));
  assert(!docs.publish("file:///tmp/forbidden"));
  assert(docs.publish(fixture) && !docs.publish(fixture));
  assert(docs.matches(u"data:text/html;base64,QQ=="sv) && !docs.matches(blank));
  assert(!docs.matches("data:text/html;base64,Qg=="sv));
  assert(docs.reject() && !docs.reject() && !docs.ready());
  assert(!docs.matches(fixture));
  using namespace qa::roles;
  assert(!installed_images());
  assert(!installed_images(qa::kHost));
  assert(!installed_images("unrecognized"));
  auto parse = [](std::initializer_list<const char*> args) {
    return entry(int(args.size()), args.begin());
  };
  assert(parse({"client"}) == Entry::Browser);
  assert(parse({"client", "--type=zygote"}) == Entry::Zygote);
  assert(parse({"client", "--type=zygote", "--no-zygote-sandbox"}) == Entry::Denied);
  constexpr auto gpu = "--type=gpu-process";
  constexpr auto gl = "--use-gl=angle";
  constexpr auto angle = "--use-angle=swiftshader";
  constexpr auto fatal = "--gpu-sandbox-failures-fatal=yes";
  auto probe = [](std::initializer_list<const char*> args) {
    return entry(int(args.size()), args.begin(), true);
  };
  constexpr auto display = "--use-gl=disabled";
  assert(display_scope() == DisplayScope::Ordinary);
  assert(!parent_is_host());
  assert(qa::hosted_prefix("host") == "QA2/host-pid/");
  assert(qa::hosted_prefix("client") == "QA2/host-client-pid/");
  for (auto role : {"host", "client"}) {
    auto prefix = qa::hosted_prefix(role);
    auto other = qa::hosted_prefix(std::string_view(role) == "host" ? "client" : "host");
    const std::string nonce = "0123456789abcdef0123456789abcdef";
    assert(qa::parse_challenge(std::string(prefix) + nonce, prefix) == nonce);
    for (auto mode : {other, std::string_view("QA2/pid-blank/"), std::string_view("QA2/owner/"),
                      std::string_view("QA2/host-display/"), std::string_view("QA2/host-client-display/")}) {
      try {
        qa::parse_challenge(std::string(mode) + nonce, prefix);
        assert(false);
      } catch (const std::runtime_error&) {}
    }
  }
  assert(!allowed_argument(display));
  assert(probe({"client", gpu, display, fatal}) == Entry::DisplayProbe);
  assert(parse({"client", gpu, display, fatal}) == Entry::Denied);
  assert(probe({"client", gpu, display}) == Entry::Denied);
  assert(probe({"client", gpu, gl, angle, fatal}) == Entry::Denied);
  assert(probe({"client", "--type=zygote", display, fatal}) == Entry::Denied);
  assert(probe({"client", "--type=utility", "--utility-sub-type=network.mojom.NetworkService",
                "--service-sandbox-type=network", display, fatal}) == Entry::Denied);
  constexpr auto utility = "--type=utility";
  constexpr auto service = "--utility-sub-type=network.mojom.NetworkService";
  constexpr auto network = "--service-sandbox-type=network";
  assert(parse({"client", utility, service, network, display}) == Entry::Denied);
  assert(probe({"client", utility, service, network, display}) == Entry::Network);
  assert(probe({"client", utility, service, network}) == Entry::Denied);
  assert(probe({"client", utility, service, "--service-sandbox-type=utility", display}) == Entry::Denied);
  assert(probe({"client", utility, "--utility-sub-type=storage.mojom.StorageService",
                network, display}) == Entry::Denied);
  assert(probe({"client", "--type=zygote", display}) == Entry::Denied);
  for (auto invalid : {gl, angle, fatal, display, "--disable-gpu", "--disable-gpu-sandbox",
                       "--no-sandbox", "--single-process", "--gpu-sandbox-start-early",
                       "--in-process-gpu", "--gpu-launcher=fake", "--disable-seccomp-filter-sandbox",
                       "--use-angle=swiftshader-webgl", "-use-gl=disabled"}) {
    assert(probe({"client", gpu, display, fatal, invalid}) == Entry::Denied);
    assert(probe({"client", utility, service, network, display, invalid}) == Entry::Denied);
  }
  assert(parse({"client", gpu, gl, angle, fatal, "--gpu-sandbox-start-early"}) == Entry::Gpu);
  assert(parse({"client", gpu, gl, angle, fatal}) == Entry::Gpu);
  assert(parse({"client", gpu, gl, angle}) == Entry::Denied);
  assert(parse({"client", gpu, gl, angle, "-gpu-sandbox-failures-fatal=yes"}) == Entry::Denied);
  for (auto invalid : {gl, angle, fatal, "-gpu-sandbox-failures-fatal=yes",
                       "-use-gl=angle", "-use-angle=swiftshader",
                       "--use-angle=swiftshader-webgl", "--use-gl=disabled", "--use-gl",
                       "--enable-features=WebGPUService", "--enable-unsafe-swiftshader"}) {
    assert(parse({"client", gpu, gl, angle, fatal, invalid}) == Entry::Denied);
  }
  assert(parse({"client", gpu, gl, fatal}) == Entry::Denied);
  assert(parse({"client", gpu, angle, fatal}) == Entry::Denied);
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
  assert(counts.report(true) == kPong);
  qa::ReportedLaunches guard;
  assert(guard.accept(counts.report(false)));
  assert(guard.refused() && guard.accept(kPong) && guard.refused());

  for (const char* malformed : {"pong/010101000000010000", "pong/010101000000010000?",
                                "pong", "pong/", "pong/0101010000000000",
                                "pong/01010100000000000A", "pong/0101010000000000000",
                                "pong/000101000000000000g"}) {
    auto next = ready(1);
    assert(next.command("ping"));
    assert(!next.event(malformed));
    invalid(next);
  }

  for (const auto& denied : {"pong/010101000000010000x", "pong/010101000000010100g", "pong/010101000000010001g",
                            "pong/ff0101000000010000g", "pong/010101000000020000g",
                            "pong/010102000000010000g"}) {
    auto next = ready(2);
    assert(next.command("ping"));
    assert(next.event(denied));
    auto finish = next;
    assert(!next.command("fixture"));
    invalid(next);
    close(finish);
  }

  for (const auto& absent : {"pong/010101000000000000g", "pong/010100000000010000g",
                             "pong/000101000000010000g", "pong/010001000000010000g"}) {
    qa::ReportedLaunches report;
    assert(report.accept(absent) && report.refused());
  }
  counts.record(Intent::GPU, true);
  assert(counts.report(true) == "pong/010201000000010001g");
  qa::ReportedLaunches reports;
  assert(reports.accept(counts.report(true)));
  assert(reports.refused());
  assert(!reports.accept(kPong));
  for (int i = 0; i <= 255; ++i) counts.record(Intent::Renderer, false);
  assert(counts.report(true) == "pong/ff0201000000010001g");
  assert(reports.accept(counts.report(true)) && reports.refused());
}

}  // namespace

int main() {
  constexpr auto order = "QA2/gpu-order/0123456789abcdef0123456789abcdef";
  assert(qa::blank_order_challenge("client", order));
  assert(!qa::blank_order_challenge("client", "QA2/owner/0123456789abcdef0123456789abcdef"));
  auto refuses = [](const auto& role, const auto& packet) {
    try {
      qa::blank_order_challenge(role, packet);
      return false;
    } catch (const std::runtime_error&) {
      return true;
    }
  };
  assert(refuses("host", order));
  assert(refuses("client", "QA2/gpu-order/short"));
  assert(refuses("client", std::string(order) + "0"));
  assert(refuses("client", "QA2/gpu-order/0123456789abcdef0123456789abcdeg"));
  constexpr auto display = "QA2/pid-blank/0123456789abcdef0123456789abcdef";
  assert(qa::blank_order_challenge("client", display, true));
  assert(!qa::blank_order_challenge("client", display));
  for (auto bad : {order, "QA2/owner/0123456789abcdef0123456789abcdef", "QA2/pid-blank/",
                   "QA2/display-blank/0123456789abcdef0123456789abcdef"}) {
    try {
      qa::blank_order_challenge("client", bad, true);
      assert(false);
    } catch (const std::runtime_error&) {}
  }
  try {
    qa::blank_order_challenge("host", display, true);
    assert(false);
  } catch (const std::runtime_error&) {}
  auto study = ready(3, true);
  assert(!study.command("fixture"));
  invalid(study);
  close(ready(3, true));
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
