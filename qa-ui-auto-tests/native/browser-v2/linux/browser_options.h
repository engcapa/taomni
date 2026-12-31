// Browser-only switches for the fixed, offline control. No child arguments
// are rewritten and no remote inspection or debugging endpoint is enabled.
#pragma once

#include "channel.h"
#include "network_policy.h"
#include "include/capi/cef_command_line_capi.h"

namespace qa::options {
inline bool matches(const cef_string_t* value, std::string_view ascii) {
  return value && value->length == ascii.size() &&
         std::equal(ascii.begin(), ascii.end(), value->str);
}

inline bool consume(cef_string_userfree_t value, std::string_view ascii) {
  bool ok = matches(value, ascii);
  cef_string_userfree_free(value);
  return ok;
}

inline void assign(cef_string_t* target, std::string_view value) {
  qa::check(cef_string_utf8_to_utf16(value.data(), value.size(), target));
}

// The pinned Linux Chromium build leaves NetworkServiceSandbox off by
// default. Request the service policy and both restrictions before startup.
// This callback runs in the browser only. No sub-process arguments are edited.
inline std::string feature_list(cef_command_line_t* args, const char* name) {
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

inline void request_network_sandbox(cef_command_line_t* args) {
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
inline void request_gpu_sandbox(cef_command_line_t* args, bool blank_order_control) {
  cef_string_t name{}, value{};
  for (const auto* option : {"disable-gpu", "disable-gpu-sandbox", "in-process-gpu",
                             "gpu-launcher", "gpu-sandbox-failures-fatal",
                             "gpu-sandbox-start-early"}) {
    assign(&name, option);
    qa::check(!args->has_switch(args, &name));
    cef_string_clear(&name);
  }
  // Chromium 5ff9b21a, OzonePlatformX11::InitializeGPU requires the display
  // connection before sandbox startup. Isolate its stock order behind the
  // blank-only handshake. Neither mode may opt out of the GPU sandbox.
  if (!blank_order_control) {
    assign(&name, "gpu-sandbox-start-early");
    args->append_switch(args, &name);
    qa::check(args->has_switch(args, &name));
    cef_string_clear(&name);
  }
  assign(&name, "gpu-sandbox-failures-fatal");
  assign(&value, "yes");
  args->append_switch_with_value(args, &name, &value);
  qa::check(consume(args->get_switch_value(args, &name), "yes"));
  cef_string_clear(&value);
  cef_string_clear(&name);
}

// Chromium's GPU-less test driver, only for the two literal QA documents.
// Keep the separate GPU process and mandatory sandbox. Never enable the unsafe WebGL
// fallback, web-facing 3D APIs, driver paths or a GPU blocklist override.
inline void software_compositor(cef_command_line_t* args, bool display_blank) {
  const auto enabled = feature_list(args, "enable-features");
  const auto disabled = feature_list(args, "disable-features");
  const auto restricted = qa::without_webgpu(enabled, disabled);
  qa::check(restricted.has_value());
  auto set = [&](const char* option, std::string_view value, bool extend = false) {
    cef_string_t key{}, text{};
    assign(&key, option);
    qa::check(extend || !args->has_switch(args, &key));
    if (value.empty()) {
      args->append_switch(args, &key);
    } else {
      assign(&text, value);
      args->append_switch_with_value(args, &key, &text);
      cef_string_clear(&text);
      qa::check(consume(args->get_switch_value(args, &key), value));
    }
    qa::check(args->has_switch(args, &key));
    cef_string_clear(&key);
  };
  if (disabled != *restricted) set("disable-features", *restricted, true);
  set("disable-3d-apis", {});
  set("disable-webgl", {});
  set("disable-webgl2", {});
  if (display_blank) {
    // Isolate GL initialization from GPU sandbox startup on machines with
    // no physical device. The external GPU process and sandbox stay mandatory.
    cef_string_t angle{};
    assign(&angle, "use-angle");
    qa::check(!args->has_switch(args, &angle));
    cef_string_clear(&angle);
    set("use-gl", "disabled");
    set("disable-gpu-compositing", {});
    set("disable-gpu-rasterization", {});
  } else {
    set("use-gl", "angle");
    set("use-angle", "swiftshader");
  }
  qa::check(feature_list(args, "enable-features") == enabled &&
            feature_list(args, "disable-features") == *restricted);
}

inline void require_wayland(cef_command_line_t* args) {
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

// The GPU initializer reports several GL and Vulkan failures only at
// verbosity one. Request only this source file. The temporary output
// remains private and only a fixed set of counts can leave the harness.
inline void gpu_diagnostics(cef_command_line_t* args) {
  cef_string_t name{}, value{};
  constexpr char kModule[] = "gpu_init=1";
  assign(&name, "vmodule");
  qa::check(!args->has_switch(args, &name));
  assign(&value, kModule);
  args->append_switch_with_value(args, &name, &value);
  qa::check(consume(args->get_switch_value(args, &name), kModule));
  cef_string_clear(&value);
  cef_string_clear(&name);
}
}  // namespace qa::options
