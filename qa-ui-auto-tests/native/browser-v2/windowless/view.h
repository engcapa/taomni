// Isolated about:blank lifetime for a Linux GPU initialization comparison.
// No navigation command, fixture, views window, accelerated frame or user input.
#pragma once

#include "paint.h"
#include "../linux/browser_options.h"
#include "../linux/offline_requests.h"
#include "include/capi/cef_render_handler_capi.h"

namespace qa::windowless {
constexpr char kHome[] = "/run/taomni-cef-qa/profile";
constexpr char kCache[] = "/run/taomni-cef-qa/profile/Default";

struct View {
  int id = 0;
  bool loaded = false;
  bool invalidated = false;
  bool observed = false;
  bool closing = false;
  bool closed = false;

  bool owns(cef_browser_t* browser) {
    return id > 0 && !closed && browser && browser->get_identifier(browser) == id;
  }
};

inline View view;  // CEF UI thread only.

inline void verify(bool ok) {
  if (!ok) _exit(119);
}

inline cef_render_handler_t* rendering() {
  auto* api = &((new Handler<cef_render_handler_t>)->api);
  api->get_view_rect = [](auto*, cef_browser_t* browser, cef_rect_t* rect) {
    verify(rect && browser && !view.closed);
    *rect = {0, 0, kWidth, kHeight};
    drop(browser);
  };
  api->get_screen_info = [](auto*, cef_browser_t* browser, cef_screen_info_t* info) -> int {
    verify(info && browser && !view.closed);
    info->device_scale_factor = 1;
    info->depth = 32;
    info->depth_per_component = 8;
    info->is_monochrome = false;
    info->rect = info->available_rect = {0, 0, kWidth, kHeight};
    drop(browser);
    return 1;
  };
  api->on_popup_show = [](auto*, cef_browser_t* browser, int show) {
    verify(!show);
    drop(browser);
  };
  api->on_accelerated_paint = [](auto*, auto*, auto, size_t, auto*, auto*) { _exit(119); };
  api->on_paint = [](auto*, cef_browser_t* browser, cef_paint_element_type_t type, size_t count,
                     const cef_rect_t* rects, const void* buffer, int width, int height) {
    verify(view.owns(browser) && type == PET_VIEW && buffer && layout(width, height, count, rects));
    // Disregard constructor frames. Bind the retained paint to the main
    // document load and to the explicit invalidation requested afterwards.
    if (view.loaded && view.invalidated && !view.closing) {
      verify(view.observed ? white(buffer) : record(buffer));
      view.observed = true;
    }
    drop(browser);
  };
  return api;
}

inline cef_life_span_handler_t* lifetime() {
  auto* api = &((new Handler<cef_life_span_handler_t>)->api);
  api->on_before_popup = [](auto*, cef_browser_t*, cef_frame_t*, int,
                            auto*, auto*, cef_window_open_disposition_t, int, auto*, auto*,
                            auto*, auto*, auto*, int*) -> int { _exit(119); };
  api->on_after_created = [](auto*, cef_browser_t* browser) {
    verify(browser && view.id == 0 && !browser->is_popup(browser));
    view.id = browser->get_identifier(browser);
    verify(view.id > 0);
    drop(browser);
  };
  api->on_before_close = [](auto*, cef_browser_t* browser) {
    verify(view.owns(browser) && view.closing);
    view.closed = true;
    drop(browser);
  };
  return api;
}

inline cef_client_t* client() {
  auto* api = &((new Handler<cef_client_t>)->api);
  api->get_render_handler = [](auto*) { return rendering(); };
  api->get_life_span_handler = [](auto*) { return lifetime(); };
  api->get_download_handler = [](auto*) { return offline::downloads(); };
  api->get_request_handler = [](auto*) {
    auto* requests = &((new Handler<cef_request_handler_t>)->api);
    requests->get_auth_credentials = [](auto*, cef_browser_t*, auto*, int, auto*, int,
                                        auto*, auto*, cef_auth_callback_t*) -> int { _exit(119); };
    requests->on_before_browse = [](auto*, cef_browser_t* browser, cef_frame_t* frame,
                                    cef_request_t* request, int, int redirect) -> int {
      verify(!redirect && !view.loaded && view.owns(browser) && frame && frame->is_main(frame) &&
             request && options::consume(request->get_url(request), "about:blank"));
      drop(request);
      drop(frame);
      drop(browser);
      return 0;
    };
    return requests;
  };
  api->get_load_handler = [](auto*) {
    auto* loads = &((new Handler<cef_load_handler_t>)->api);
    loads->on_load_end = [](auto*, cef_browser_t* browser, cef_frame_t* frame, int) {
      verify(!view.loaded && view.owns(browser) && frame && frame->is_main(frame) &&
             options::consume(frame->get_url(frame), "about:blank"));
      view.loaded = true;
      drop(frame);
      drop(browser);
    };
    return loads;
  };
  return api;
}

inline cef_browser_t* open_view() {
  auto* global = cef_request_context_get_global_context();
  check(global && options::consume(global->get_cache_path(global), kCache));
  auto* handler = offline::create_handler();
  auto* context = cef_request_context_cef_create_context_shared(global, retain(handler));
  check(context != nullptr);

  cef_window_info_t window{};
  window.size = sizeof(window);
  window.runtime_style = CEF_RUNTIME_STYLE_ALLOY;
  window.windowless_rendering_enabled = 1;
  window.bounds = {0, 0, kWidth, kHeight};
  cef_browser_settings_t settings{};
  settings.size = sizeof(settings);
  settings.webgl = STATE_DISABLED;
  settings.windowless_frame_rate = kRate;
  settings.background_color = 0xffffffff;
  cef_string_t blank{};
  options::assign(&blank, "about:blank");
  auto* browser = cef_browser_host_create_browser_sync(
      &window, client(), &blank, &settings, nullptr, retain(context));
  cef_string_clear(&blank);
  check(view.owns(browser) && options::consume(context->get_cache_path(context), kCache));
  offline::verify_binding(browser, context, handler);
  drop(handler);
  drop(context);
  auto* host = browser->get_host(browser);
  check(host && host->is_window_rendering_disabled(host) &&
        !host->get_window_handle(host) && host->get_windowless_frame_rate(host) == kRate);
  host->was_resized(host);
  drop(host);
  return browser;
}
}  // namespace qa::windowless
