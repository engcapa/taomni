// Standalone C control only. The native Linux Alloy host closes an X11
// window. Use the same SDK's Views widget for the Wayland-only namespace.
#pragma once

#include "cef_handlers.h"
#include "channel.h"
#include "wayland_policy.h"

#include "include/capi/cef_browser_capi.h"
#include "include/capi/cef_client_capi.h"
#include "include/capi/views/cef_browser_view_capi.h"
#include "include/capi/views/cef_browser_view_delegate_capi.h"
#include "include/capi/views/cef_window_capi.h"
#include "include/capi/views/cef_window_delegate_capi.h"

namespace qa::views {
// Exactly one BrowserView, touched only on the CEF UI thread. The retained
// reference lives until the top-level Window has been destroyed.
inline cef_browser_view_t* content = nullptr;
inline WindowLifetime lifetime;
inline bool rejected = false;

inline int can_close(cef_window_delegate_t*, cef_window_t* window) {
  // Close comes from the authenticated owner, never the compositor alone.
  bool allowed = false;
  if (content && lifetime.requested()) {
    auto* browser = content->get_browser(content);
    if (browser) {
      auto* host = browser->get_host(browser);
      allowed = host && host->try_close_browser(host);
      drop(host);
      drop(browser);
    } else {
      // This can happen after on_before_close. Completion still requires
      // both the browser and the window destruction callbacks.
      allowed = true;
    }
  } else {
    rejected = true;
  }
  drop(window);
  return allowed;
}

inline cef_window_delegate_t* window_delegate() {
  auto* delegate = &((new Handler<cef_window_delegate_t>)->api);
  delegate->get_window_runtime_style = [](auto*) { return CEF_RUNTIME_STYLE_ALLOY; };
  delegate->base.base.get_preferred_size = [](auto*, cef_view_t* view) {
    drop(view);
    return cef_size_t{kWidth, kHeight};
  };
  // The compositor observes the complete surface. Exclude client-side
  // decorations at creation instead of masking bytes in the observation.
  delegate->is_frameless = [](auto*, cef_window_t* window) -> int {
    drop(window);
    return 1;
  };
  delegate->on_window_created = [](auto*, cef_window_t* window) {
    if (lifetime.created() && content) {
      // add_child_view consumes its own CEF reference.
      auto* panel = &window->base;
      panel->add_child_view(panel, retain(&content->base));
      window->show(window);
    } else {
      rejected = true;
    }
    drop(window);
  };
  delegate->can_close = can_close;
  delegate->on_window_closing = [](auto*, cef_window_t* window) {
    if (!lifetime.closing()) rejected = true;
    drop(window);
  };
  delegate->on_window_destroyed = [](auto*, cef_window_t* window) {
    if (!lifetime.destroyed()) rejected = true;
    drop(content);
    content = nullptr;
    drop(window);
  };
  return delegate;
}

inline cef_browser_t* create(cef_client_t* client, const cef_string_t* blank,
                             const cef_browser_settings_t* settings, cef_request_context_t* context) {
  check(!content);
  auto* delegate = &((new Handler<cef_browser_view_delegate_t>)->api);
  delegate->get_browser_runtime_style = [](auto*) { return CEF_RUNTIME_STYLE_ALLOY; };
  content = cef_browser_view_create(client, blank, settings, nullptr, context, delegate);
  check(content);
  auto* window = cef_window_create_top_level(window_delegate());
  check(window && content && !rejected && !window->is_closed(window) &&
        window->get_runtime_style(window) == CEF_RUNTIME_STYLE_ALLOY &&
        content->get_runtime_style(content) == CEF_RUNTIME_STYLE_ALLOY);
  drop(window);
  return content->get_browser(content);
}

// This identifies the CEF widget. It provides no independent compositor
// pixels and cannot admit a document.
inline bool ready(cef_window_handle_t handle) {
  if (!content || rejected || !handle) return false;
  auto* view = &content->base;
  if (!view->is_valid(view) || !view->is_attached(view) || !view->is_drawn(view)) return false;
  auto* window = view->get_window(view);
  if (!window) return false;
  auto* root = &window->base.base;
  const auto size = root->get_size(root);
  const auto bounds = view->get_bounds(view);
  bool valid = !window->is_closed(window) && root->is_visible(root) &&
               window->get_window_handle(window) == handle &&
               covers_window(size.width, size.height, bounds.x, bounds.y, bounds.width, bounds.height);
  drop(window);
  return valid;
}

inline bool destroyed() {
  return lifetime.complete() && !rejected && !content;
}
}  // namespace qa::views
