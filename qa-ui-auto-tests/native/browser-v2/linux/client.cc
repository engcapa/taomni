// Standalone C control only. The parent never supplies a URL, frame or script.
#include "channel.h"
#include "control_order.h"
#include "network_policy.h"
#include "direct_service.h"
#include "wayland_window.h"

#include "include/capi/cef_app_capi.h"
#include "include/capi/cef_browser_capi.h"
#include "include/capi/cef_browser_process_handler_capi.h"
#include "include/capi/cef_client_capi.h"
#include "include/capi/cef_parser_capi.h"
#include "include/cef_api_hash.h"
#include "include/cef_version.h"
#include "include/cef_version_info.h"

#include <chrono>
#include <cstdio>

#if !defined(__linux__) || !defined(__x86_64__) || CEF_API_VERSION != 15800
#error "This entry is only for the pinned Linux x86-64 CEF QA build."
#endif

namespace {
using Clock = std::chrono::steady_clock;
constexpr char kVersion[] = "158.0.7+g8900448+chromium-158.0.8127.108";
constexpr char kApi[] = "8897ebe542a667ae7611766e9f5be0d6d3d4d471";
constexpr char kCommit[] = "89004482e7003e635a6178275ac8c294c1512103";
constexpr char kResources[] = "/opt/taomni-cef-qa";
constexpr char kRoot[] = "/run/taomni-cef-qa/profile";
constexpr char kCache[] = "/run/taomni-cef-qa/profile/Default";
constexpr char kFixture[] =
    "<!doctype html><meta charset=utf-8>"
    "<meta http-equiv=Content-Security-Policy "
    "content=\"default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'\">"
    "<body style='background:#12846f;color:white;font:42px sans-serif'>Taomni CEF QA 158"
    "<script>document.title='taomni-qa-'+(79*2);</script>";
static_assert(std::string_view(CEF_VERSION) == kVersion);
static_assert(std::string_view(CEF_COMMIT_HASH) == kCommit);
static_assert(std::string_view(CEF_SANDBOX_COMPAT_HASH).empty());

struct State {
  bool wayland = false;
  bool policyRequested = false;
  bool blank = false;
  bool released = false;
  bool script = false;
  bool closed = false;
  bool rejected = false;
  std::string fixture;
} state;  // Accessed only from the main CEF UI thread.

using qa::Handler;
using qa::drop;

bool matches(const cef_string_t* value, std::string_view ascii) {
  return value && value->length == ascii.size() &&
         std::equal(ascii.begin(), ascii.end(), value->str);
}

bool consume(cef_string_userfree_t value, std::string_view ascii) {
  bool ok = matches(value, ascii);
  cef_string_userfree_free(value);
  return ok;
}

void assign(cef_string_t* target, std::string_view value) {
  qa::check(cef_string_utf8_to_utf16(value.data(), value.size(), target));
}

// The pinned Linux Chromium build leaves NetworkServiceSandbox off by
// default. Request the service policy and both restrictions before startup.
// This callback runs in the browser only. No sub-process arguments are edited.
std::string feature_list(cef_command_line_t* args, const char* name) {
  cef_string_t key{};
  assign(&key, name);
  const bool present = args->has_switch(args, &key);
  auto value = present ? args->get_switch_value(args, &key) : nullptr;
  cef_string_clear(&key);
  if (!present) return {};
  // Reject an ambiguous list, including a lossy conversion of any trial.
  qa::check(value && value->str && value->length && value->length <= 32768);
  std::string result;
  for (size_t i = 0; i < value->length; ++i) {
    qa::check(value->str[i] < 128);
    result.push_back(static_cast<char>(value->str[i]));
  }
  cef_string_userfree_free(value);
  return result;
}

void request_network_sandbox(cef_command_line_t* args) {
  qa::check(args && args->is_valid(args) && !args->is_read_only(args));
  auto disabled = feature_list(args, "disable-features");
  auto features = qa::network_features(feature_list(args, "enable-features"), disabled);
  qa::check(features.has_value());
  cef_string_t key{}, value{};
  assign(&key, "enable-features");
  assign(&value, *features);
  args->append_switch_with_value(args, &key, &value);
  cef_string_clear(&value);
  cef_string_clear(&key);
  for (auto flag : {"disable-background-networking", "disable-component-update", "no-first-run"}) {
    assign(&key, flag);
    args->append_switch(args, &key);
    qa::check(args->has_switch(args, &key));
    cef_string_clear(&key);
  }
  qa::check(feature_list(args, "enable-features") == *features &&
            feature_list(args, "disable-features") == disabled);
}

// Request early startup before Ozone/GL may create worker threads. Refuse
// existing controls instead of overriding an ambiguous browser command line.
// Only the independent observer can establish the effective GPU policy.
void request_gpu_sandbox(cef_command_line_t* args) {
  cef_string_t name{}, value{};
  for (const auto* option : {"disable-gpu", "disable-gpu-sandbox", "in-process-gpu",
                             "gpu-launcher", "gpu-sandbox-failures-fatal",
                             "gpu-sandbox-start-early"}) {
    assign(&name, option);
    qa::check(!args->has_switch(args, &name));
    cef_string_clear(&name);
  }
  assign(&name, "gpu-sandbox-start-early");
  args->append_switch(args, &name);
  qa::check(args->has_switch(args, &name));
  cef_string_clear(&name);
  assign(&name, "gpu-sandbox-failures-fatal");
  assign(&value, "yes");
  args->append_switch_with_value(args, &name, &value);
  qa::check(consume(args->get_switch_value(args, &name), "yes"));
  cef_string_clear(&value);
  cef_string_clear(&name);
}

void require_wayland(cef_command_line_t* args) {
  cef_string_t name{}, backend{};
  assign(&name, "ozone-platform");
  assign(&backend, "wayland");
  if (!args->has_switch(args, &name)) {
    args->append_switch_with_value(args, &name, &backend);
  }
  qa::check(consume(args->get_switch_value(args, &name), "wayland"));
  cef_string_clear(&backend);
  cef_string_clear(&name);
}

// CEF may call this on either the UI or IO thread. Only the bounded counter
// set crosses threads. Never edit or keep a child command line.
qa::LaunchCounts launches;

std::string child_label(cef_command_line_t* args, const char* option) {
  cef_string_t key{};
  assign(&key, option);
  auto value = args->get_switch_value(args, &key);
  const bool present = args->has_switch(args, &key);
  cef_string_clear(&key);
  std::string result;
  if (value && value->str && value->length && value->length <= 128) {
    for (size_t i = 0; i < value->length; ++i) {
      if (value->str[i] < 33 || value->str[i] > 126) {
        result.clear();
        break;
      }
      result.push_back(static_cast<char>(value->str[i]));
    }
  }
  if (value) cef_string_userfree_free(value);
  qa::check(present == !result.empty());
  return result;
}

bool unsafe_child(cef_command_line_t* args) {
  for (auto option : qa::roles::kForbidden) {
    cef_string_t key{};
    assign(&key, option);
    const bool present = args->has_switch(args, &key);
    cef_string_clear(&key);
    if (present) return true;
  }
  return false;
}

// Chromium 5ff9b21a launches the GPU directly if only the generic
// sandboxed zygote is requested. Never apply this to writable installs.
void require_protected_launch(cef_command_line_t* args) {
  qa::check(!unsafe_child(args) && qa::roles::installed_images());
  cef_string_t name{};
  assign(&name, qa::roles::kOnlySandboxedZygote);
  qa::check(!args->has_switch(args, &name));
  args->append_switch(args, &name);
  qa::check(args->has_switch(args, &name));
  cef_string_clear(&name);
}

cef_browser_process_handler_t* process_observer() {
  auto* handler = &((new Handler<cef_browser_process_handler_t>)->api);
  handler->on_before_child_process_launch = [](auto*, cef_command_line_t* args) {
    try {
      qa::check(args && args->is_valid(args));
      launches.record(qa::intent(child_label(args, "type"), child_label(args, "utility-sub-type"),
                                 child_label(args, "service-sandbox-type")), unsafe_child(args));
    } catch (...) {
      // Preserve the failure independently of a later healthy replacement.
      try {
        launches.record(qa::Intent::Unsafe, true);
      } catch (...) {
        _exit(119);
      }
    }
    drop(args);
  };
  return handler;
}

cef_app_t* browser_policy() {
  auto* app = &((new Handler<cef_app_t>)->api);
  app->get_browser_process_handler = [](cef_app_t*) {
    try {
      return process_observer();
    } catch (...) {
      _exit(119);
    }
  };
  app->on_before_command_line_processing = [](cef_app_t*, const cef_string_t* kind,
                                               cef_command_line_t* args) {
    try {
      qa::check(!state.policyRequested && (!kind || !kind->length));
      require_protected_launch(args);
      request_network_sandbox(args);
      request_gpu_sandbox(args);
      if (state.wayland) require_wayland(args);
      drop(args);
      state.policyRequested = true;
    } catch (...) {
      // No exception crosses CEF's C callback. Nothing can be released.
      std::fputs("CEF QA browser policy refused\n", stderr);
      _exit(119);
    }
  };
  return app;
}

cef_client_t* create_client() {
  auto* client = &((new Handler<cef_client_t>)->api);
  client->get_life_span_handler = [](cef_client_t*) {
    auto* life = &((new Handler<cef_life_span_handler_t>)->api);
    life->on_before_popup = [](auto*, cef_browser_t* browser, cef_frame_t* frame, int,
                               auto*, auto*, cef_window_open_disposition_t, int, auto*, auto*,
                               auto*, auto*, auto*, int*) -> int {
      drop(frame);
      drop(browser);
      state.rejected = true;
      return 1;
    };
    life->on_before_close = [](auto*, cef_browser_t* browser) {
      state.closed = true;
      drop(browser);
    };
    return life;
  };
  client->get_request_handler = [](cef_client_t*) {
    auto* handler = &((new Handler<cef_request_handler_t>)->api);
    handler->on_before_browse = [](auto*, cef_browser_t* browser, cef_frame_t* frame,
                                    cef_request_t* request, int, int redirect) -> int {
      bool ok = !redirect && frame->is_main(frame);
      auto url = request->get_url(request);
      ok = ok && (state.released ? matches(url, state.fixture) : matches(url, "about:blank"));
      cef_string_userfree_free(url);
      drop(request);
      drop(frame);
      drop(browser);
      if (!ok) state.rejected = true;
      return !ok;
    };
    return handler;
  };
  client->get_load_handler = [](cef_client_t*) {
    auto* handler = &((new Handler<cef_load_handler_t>)->api);
    handler->on_load_end = [](auto*, cef_browser_t* browser, cef_frame_t* frame, int) {
      if (frame->is_main(frame) && !state.released) {
        state.blank = consume(frame->get_url(frame), "about:blank");
        if (!state.blank) state.rejected = true;
      }
      drop(frame);
      drop(browser);
    };
    return handler;
  };
  client->get_display_handler = [](cef_client_t*) {
    auto* handler = &((new Handler<cef_display_handler_t>)->api);
    handler->on_title_change = [](auto*, cef_browser_t* browser, const cef_string_t* title) {
      if (state.released && matches(title, "taomni-qa-158")) state.script = true;
      drop(browser);
    };
    return handler;
  };
  return client;
}

bool initialize(const cef_main_args_t& args) {
  cef_settings_t settings{};
  settings.size = sizeof(settings);
  settings.no_sandbox = 0;
  settings.command_line_args_disabled = 1;
  settings.log_severity = LOGSEVERITY_ERROR;
  assign(&settings.root_cache_path, kRoot);
  assign(&settings.cache_path, kCache);
  assign(&settings.resources_dir_path, kResources);
  assign(&settings.locales_dir_path, "/opt/taomni-cef-qa/locales");
  assign(&settings.log_file, "/run/taomni-cef-qa/cef.log");
  bool result = cef_initialize(&args, &settings, browser_policy(), nullptr);
  for (auto* field : {&settings.root_cache_path, &settings.cache_path,
                      &settings.resources_dir_path, &settings.locales_dir_path,
                      &settings.log_file}) {
    cef_string_clear(field);
  }
  return result && state.policyRequested;
}

cef_browser_t* create_blank() {
  auto* context = cef_request_context_get_global_context();
  qa::check(context != nullptr);
  bool isolated = consume(context->get_cache_path(context), kCache);
  drop(&context->base);
  qa::check(isolated);

  cef_window_info_t window{};
  window.size = sizeof(window);
  window.bounds = {80, 80, 800, 500};
  window.runtime_style = CEF_RUNTIME_STYLE_ALLOY;
  assign(&window.window_name, "Taomni CEF QA");
  cef_browser_settings_t settings{};
  settings.size = sizeof(settings);
  cef_string_t blank{};
  assign(&blank, "about:blank");
  auto* browser = state.wayland
      ? qa::views::create(create_client(), &blank, &settings)
      : cef_browser_host_create_browser_sync(
            &window, create_client(), &blank, &settings, nullptr, nullptr);
  cef_string_clear(&window.window_name);
  cef_string_clear(&blank);
  qa::check(browser != nullptr);
  return browser;
}

void release_fixture(cef_browser_t* browser) {
  // There is no compositor pixel proof yet on native Wayland.
  qa::check(!state.wayland && !state.released && state.blank && !state.rejected);
  auto* frame = browser->get_main_frame(browser);
  qa::check(frame && consume(frame->get_url(frame), "about:blank"));
  auto encoded = cef_base64_encode(kFixture, sizeof(kFixture) - 1);
  qa::check(encoded != nullptr);
  state.fixture = "data:text/html;base64,";
  for (size_t i = 0; i < encoded->length; ++i) {
    qa::check(encoded->str[i] < 128);
    state.fixture += static_cast<char>(encoded->str[i]);
  }
  cef_string_userfree_free(encoded);
  cef_string_t url{};
  assign(&url, state.fixture);
  state.released = true;
  frame->load_url(frame, &url);
  cef_string_clear(&url);
  drop(frame);
}

void run(qa::Channel& channel) {
  qa::ControlOrder order;
  auto send = [&](std::string_view event) {
    qa::check(order.event(event));
    channel.send(event);
  };
  send("initialized");
  auto* browser = create_blank();
  bool notified = false;
  bool script_sent = false;
  bool closing = false;
  std::string last_report;
  auto deadline = Clock::now() + std::chrono::milliseconds(qa::kIdleMs);
  while (Clock::now() < deadline) {
    cef_do_message_loop_work();
    qa::check(!state.rejected && !qa::views::rejected);
    if (state.closed) {
      qa::check(closing);
      if (!state.wayland || qa::views::destroyed()) break;
      usleep(5000);
      continue;
    }
    if (state.blank && !notified && !closing) {
      auto* host = browser->get_host(browser);
      qa::check(host);
      const auto handle = host->get_window_handle(host);
      qa::check(handle && (!state.wayland || qa::views::ready(handle)));
      drop(host);
      send("blank");
      notified = true;
    }
    if (state.script && !script_sent && !closing) {
      send("script");
      script_sent = true;
    }
    if (closing) {
      usleep(5000);
      continue;
    }
    if (!channel.readable(10)) continue;
    auto command = channel.receive(0);
    qa::check(order.command(command));
    if (command == "ping") {
      last_report = launches.report();
      send(last_report);
    } else if (command == "fixture" && notified) {
      qa::check(!last_report.empty() && last_report == launches.report());
      release_fixture(browser);
    } else if (command == "close") {
      if (state.wayland) qa::check(qa::views::lifetime.request());
      closing = true;
      auto* host = browser->get_host(browser);
      qa::check(host != nullptr);
      host->close_browser(host, 1);
      drop(host);
    } else {
      qa::check(false);
    }
    deadline = Clock::now() + std::chrono::milliseconds(qa::kIdleMs);
  }
  qa::check(closing && state.closed && (!state.wayland || qa::views::destroyed()));
  drop(browser);
  cef_shutdown();
  send("stopped");
}

void verify_abi() {
  auto* hash = cef_api_hash(CEF_API_VERSION, 0);
  auto* commit = cef_api_hash(CEF_API_VERSION, 2);
  qa::check(hash && commit && std::string_view(hash) == kApi &&
            std::string_view(commit) == kCommit && cef_api_version() == CEF_API_VERSION);
  cef_version_info_t info{};
  info.size = sizeof(info);
  cef_version_info_all(&info);
  qa::check(info.cef_version_major == 158 && info.cef_version_minor == 0 &&
            info.cef_version_patch == 7 && info.chrome_version_major == 158 &&
            info.chrome_version_minor == 0 && info.chrome_version_build == 8127 &&
            info.chrome_version_patch == 108 && !info.sandbox_compat_hash[0]);
}
}  // namespace

int main(int argc, char** argv) {
  try {
    qa::check(qa::roles::installed_images());
    using qa::roles::Entry;
    const auto role = qa::roles::entry(argc, argv);
    qa::check(role != Entry::Denied);
    if (role != Entry::Browser) qa::check(getenv(qa::kControl) == nullptr);
    if (role == Entry::Gpu || role == Entry::Network) {
      if (!qa::roles::isolate_service()) {
        std::fputs("CEF QA direct service isolation failed\n", stderr);
        _exit(119);
      }
    }
    verify_abi();
    cef_main_args_t args{argc, argv};
    if (role != Entry::Browser) {
      auto result = cef_execute_process(&args, nullptr, nullptr);
      return result < 0 ? 123 : result;
    }
    qa::check(argc == 1);
    int fd = qa::inherited_socket(qa::kClient);
    qa::Channel channel(fd, getppid());
    channel.connect_to_owner("client");
    qa::check(cef_execute_process(&args, nullptr, nullptr) < 0);
    auto display = qa::display(getenv("DISPLAY"), getenv("XAUTHORITY"), getenv("WAYLAND_DISPLAY"),
                               getenv("WAYLAND_SOCKET"), getenv("XDG_SESSION_TYPE"),
                               getenv("GDK_BACKEND"));
    qa::check(display != qa::Display::Invalid);
    state.wayland = display == qa::Display::Wayland;
    qa::check(initialize(args));
    run(channel);
    return 0;
  } catch (...) {
    std::fputs("CEF QA client refused the session\n", stderr);
    // Do not call cef_shutdown with a browser still alive on channel loss.
    _exit(119);
  }
}
