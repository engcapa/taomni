// Independent CEF OSR startup probe. Neither this process nor its peer
// has a message for navigation. The ordinary display matrix is unchanged.
#include "../linux/control_order.h"
#include "../linux/service_guard.h"
#include "fork_policy.h"
#include "view.h"

#include "include/capi/cef_app_capi.h"
#include "include/capi/cef_browser_process_handler_capi.h"
#include "include/cef_api_hash.h"
#include "include/cef_version.h"
#include "include/cef_version_info.h"

#include <chrono>
#include <cstdio>

#if !defined(__linux__) || !defined(__x86_64__) || CEF_API_VERSION != 15800
#error "Only the Linux x86-64 isolated CEF comparison is supported."
#endif

namespace qa::windowless {
static_assert(std::string_view(CEF_VERSION) == "158.0.7+g8900448+chromium-158.0.8127.108");
static_assert(std::string_view(CEF_COMMIT_HASH) == "89004482e7003e635a6178275ac8c294c1512103");
static_assert(std::string_view(CEF_SANDBOX_COMPAT_HASH).empty());
// Two disjoint signed clients. There is no runtime choice or automatic
// fallback. Both must start a separate sandboxed GPU process.
#if defined(TAOMNI_QA_CPU_VIEW)
static_assert(TAOMNI_QA_CPU_VIEW == 1);
constexpr bool kCpuView = true;
#else
constexpr bool kCpuView = false;
#endif
LaunchCounts launches;
bool configured = false;

void verify_abi() {
  auto* api = cef_api_hash(CEF_API_VERSION, 0);
  auto* commit = cef_api_hash(CEF_API_VERSION, 2);
  check(api && std::string_view(api) == "8897ebe542a667ae7611766e9f5be0d6d3d4d471" &&
        commit && std::string_view(commit) == CEF_COMMIT_HASH && cef_api_version() == CEF_API_VERSION);
  cef_version_info_t version{};
  version.size = sizeof(version);
  cef_version_info_all(&version);
  check(version.cef_version_major == 158 && version.cef_version_minor == 0 &&
        version.cef_version_patch == 7 && version.chrome_version_major == 158 &&
        version.chrome_version_minor == 0 && version.chrome_version_build == 8127 &&
        version.chrome_version_patch == 108 && !version.sandbox_compat_hash[0]);
}

bool absent(cef_command_line_t* args, std::string_view option) {
  cef_string_t key{};
  options::assign(&key, option);
  const bool present = args->has_switch(args, &key);
  cef_string_clear(&key);
  return !present;
}

void safe(cef_command_line_t* args) {
  check(args && args->is_valid(args));
  for (auto option : roles::kForbidden) check(absent(args, option));
  check(absent(args, "ozone-dump-file") && absent(args, "headless"));
}

void append(cef_command_line_t* args, const char* name, const char* value = nullptr) {
  check(absent(args, name));
  cef_string_t key{}, text{};
  options::assign(&key, name);
  if (value) {
    options::assign(&text, value);
    args->append_switch_with_value(args, &key, &text);
    cef_string_clear(&text);
    check(options::consume(args->get_switch_value(args, &key), value));
  } else {
    args->append_switch(args, &key);
  }
  check(args->has_switch(args, &key));
  cef_string_clear(&key);
}

std::string label(cef_command_line_t* args, const char* option) {
  auto value = options::feature_list(args, option);
  check(value.size() <= 128 && std::all_of(value.begin(), value.end(),
        [](char c) { return c >= 33 && c <= 126; }));
  return value;
}

cef_app_t* policy() {
  auto* app = &((new Handler<cef_app_t>)->api);
  app->get_browser_process_handler = [](auto*) {
    auto* observer = &((new Handler<cef_browser_process_handler_t>)->api);
    observer->on_before_child_process_launch = [](auto*, cef_command_line_t* args) {
      try {
        safe(args);
        launches.record(intent(label(args, "type"), label(args, "utility-sub-type"),
                               label(args, "service-sandbox-type")), false);
        drop(args);
      } catch (...) {
        _exit(119);
      }
    };
    return observer;
  };
  app->on_before_command_line_processing = [](auto*, const cef_string_t* kind, cef_command_line_t* args) {
    try {
      check(!configured && (!kind || !kind->length) && roles::installed_images());
      safe(args);
      check(!args->is_read_only(args));
      append(args, roles::kOnlySandboxedZygote);
      append(args, "ozone-platform", "headless");
      options::request_network_sandbox(args);
      // Both OSR builds use headless Ozone. Neither needs the display
    // connection which forces the X11 comparison to use the stock order.
    options::request_gpu_sandbox(args, false);
      options::software_compositor(args, kCpuView);
      options::gpu_diagnostics(args);
      safe(args);
      drop(args);
      configured = true;
    } catch (...) {
      std::fputs("CEF windowless policy refused\n", stderr);
      _exit(119);
    }
  };
  return app;
}

void initialize(const cef_main_args_t& args) {
  cef_settings_t settings{};
  settings.size = sizeof(settings);
  settings.no_sandbox = 0;
  settings.command_line_args_disabled = 1;
  settings.windowless_rendering_enabled = 1;
  settings.log_severity = LOGSEVERITY_ERROR;
  options::assign(&settings.root_cache_path, kHome);
  options::assign(&settings.cache_path, kCache);
  options::assign(&settings.resources_dir_path, "/opt/taomni-cef-qa");
  options::assign(&settings.locales_dir_path, "/opt/taomni-cef-qa/locales");
  options::assign(&settings.log_file, "/run/taomni-cef-qa/cef.log");
  check(cef_initialize(&args, &settings, policy(), nullptr) && configured);
  for (auto* field : {&settings.root_cache_path, &settings.cache_path,
                      &settings.resources_dir_path, &settings.locales_dir_path, &settings.log_file}) {
    cef_string_clear(field);
  }
}

void observe(Channel& channel) {
  using Clock = std::chrono::steady_clock;
  ControlOrder order(true);
  auto send = [&](std::string_view value) {
    check(order.event(value));
    channel.send(value);
  };
  send("initialized");
  auto* browser = open_view();
  std::fputs("CEF QA windowless view established\n", stderr);
  auto limit = Clock::now() + std::chrono::milliseconds(kIdleMs);
  bool notified = false;
  while (!view.closed && Clock::now() < limit) {
    cef_do_message_loop_work();
    if (view.closed) break;
    if (view.closing) {
      usleep(5000);
      continue;
    }
    if (view.paint.request(view.loaded)) {
      auto* host = browser->get_host(browser);
      check(host && view.owns(browser));
      std::fputs("CEF QA windowless invalidation requested\n", stderr);
      host->invalidate(host, PET_VIEW);
      drop(host);
    }
    if (view.paint.observed && !notified) {
      check(offline::policy.ready());
      std::fputs("CEF QA windowless paint acknowledged\n", stderr);
      send("blank");
      notified = true;
    }
    if (!channel.readable(10)) continue;
    auto packet = channel.receive(0);
    limit = Clock::now() + std::chrono::milliseconds(kIdleMs);
    check(notified && order.command(packet));
    if (packet == "ping") {
      send(launches.report(offline::policy.ready()));
    } else {
      check(packet == "close");
      view.closing = true;
      auto* host = browser->get_host(browser);
      check(host && view.owns(browser));
      host->close_browser(host, 1);
      drop(host);
    }
  }
  check(notified && view.closing && view.closed);
  drop(browser);
  cef_shutdown();
  send("stopped");
}

int run(int argc, char** argv) {
  using roles::Entry;
  check(roles::installed_images() && roles::display_scope() == roles::DisplayScope::Ordinary &&
        roles::display_marker("/opt/taomni-windowless-blank") == !kCpuView &&
        roles::display_marker("/opt/taomni-cpu-view-blank") == kCpuView);
  const auto role = roles::entry(argc, argv, kCpuView);
  check(role != Entry::Denied && role != (kCpuView ? Entry::Gpu : Entry::DisplayProbe));
  if (role != Entry::Browser) check(!getenv(kControl));
  if (role == Entry::Gpu || role == Entry::DisplayProbe || role == Entry::Network) {
    check(scope::service());
    // Only PID 1 returns here. Its wait-only guardian has a different
    // policy. Chromium must still install the role-specific filter.
    check(fork_policy::install<fork_policy::Scope::Service>());
  }
  if (role == Entry::Zygote) check(fork_policy::install());
  verify_abi();
  cef_main_args_t args{argc, argv};
  if (role != Entry::Browser) {
    const auto status = cef_execute_process(&args, nullptr, nullptr);
    return status < 0 ? 123 : status;
  }
  check(!getenv("DISPLAY") && !getenv("XAUTHORITY") && !getenv("WAYLAND_DISPLAY") &&
        !getenv("WAYLAND_SOCKET"));
  const int fd = inherited_socket(kClient);
  Channel channel(fd, getppid());
  check(channel.connect_to_owner("client", true));
  check(cef_execute_process(&args, nullptr, nullptr) < 0);
  initialize(args);
  observe(channel);
  return 0;
}
}  // namespace qa::windowless

int main(int argc, char** argv) {
  try {
    return qa::windowless::run(argc, argv);
  } catch (...) {
    std::fputs("CEF windowless session refused\n", stderr);
    _exit(119);
  }
}
