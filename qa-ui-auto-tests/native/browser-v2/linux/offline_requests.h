// Explicit context for the isolated Alloy window. The browser's global
// context is only the storage owner. Never hand a callback to a page.
#pragma once

#include "cef_handlers.h"
#include "channel.h"
#include "document_policy.h"

#include "include/capi/cef_browser_capi.h"
#include "include/capi/cef_client_capi.h"
#include "include/capi/cef_request_context_capi.h"
#include "include/capi/cef_request_context_handler_capi.h"
#include "include/capi/cef_resource_request_handler_capi.h"

#include <cstdio>

namespace qa::offline {
inline DocumentPolicy policy;

inline void refuse() {
  // Fixed, bounded diagnostic. Never print the request, user data or origin.
  if (policy.reject()) std::fputs("CEF QA document request refused\n", stderr);
}

inline bool permits(cef_browser_t* browser, cef_frame_t* frame, cef_request_t* request,
                    int navigation, int download) {
  if (!browser || !frame || !request || !frame->is_main(frame) ||
      request->get_resource_type(request) != RT_MAIN_FRAME) return false;
  auto* url = request->get_url(request);
  auto* method = request->get_method(request);
  auto* body = request->get_post_data(request);
  const bool plain_get = !body && method && method->str && method->length == 3 &&
                         method->str[0] == 'G' && method->str[1] == 'E' && method->str[2] == 'T';
  const bool allowed = url && url->str &&
      policy.allows(std::basic_string_view(url->str, url->length), true,
                    navigation == 1, download != 0, plain_get);
  drop(body);
  if (method) cef_string_userfree_free(method);
  if (url) cef_string_userfree_free(url);
  return allowed;
}

inline cef_resource_request_handler_t* inspect(
    cef_request_context_handler_t*, cef_browser_t* browser, cef_frame_t* frame,
    cef_request_t* request, int navigation, int download, const cef_string_t*, int* disable_default) {
  const bool allowed = permits(browser, frame, request, navigation, download);
  drop(request);
  drop(frame);
  drop(browser);
  if (allowed) return nullptr;
  refuse();
  // No fallback handler may process a denied request, including an origin
  // without a browser or frame. This context is attached to a single view.
  if (!disable_default) _exit(119);
  *disable_default = 1;
  try {
    auto* block = &((new Handler<cef_resource_request_handler_t>)->api);
    block->on_before_resource_load = [](auto*, cef_browser_t* owner, cef_frame_t* source,
                                         cef_request_t* resource, cef_callback_t* callback) {
      drop(callback);
      drop(resource);
      drop(source);
      drop(owner);
      return RV_CANCEL;
    };
    return block;
  } catch (...) {
    _exit(119);
  }
}

inline cef_request_context_handler_t* create_handler() {
  auto* handler = &((new Handler<cef_request_context_handler_t>)->api);
  handler->get_resource_request_handler = inspect;
  handler->on_request_context_initialized = [](auto*, cef_request_context_t* context) {
    if (context) policy.initialized();
    else refuse();
    drop(context);
  };
  return handler;
}

inline void verify_binding(cef_browser_t* browser, cef_request_context_t* expected,
                           cef_request_context_handler_t* handler) {
  auto* host = browser->get_host(browser);
  check(host != nullptr);
  auto* actual = host->get_request_context(host);
  drop(host);
  check(actual != nullptr);
  auto* attached = actual->get_handler(actual);
  const bool matching = attached == handler && actual->is_same(actual, retain(expected));
  drop(attached);
  drop(actual);
  check(matching);
  policy.bound();
}

inline cef_download_handler_t* downloads() {
  try {
    auto* handler = &((new Handler<cef_download_handler_t>)->api);
    handler->can_download = [](auto*, cef_browser_t* browser, auto*, auto*) -> int {
      refuse();
      drop(browser);
      return 0;
    };
    handler->on_before_download = [](auto*, cef_browser_t* browser, cef_download_item_t* item,
                                     auto*, cef_before_download_callback_t* callback) -> int {
      refuse();
      drop(callback);
      drop(item);
      drop(browser);
      return 0;  // Alloy defaults to cancellation.
    };
    return handler;
  } catch (...) {
    _exit(119);
  }
}
}  // namespace qa::offline
