#pragma once
#include "include/cef_client.h"
#include <functional>

namespace tao_browser {

// A separate, ephemeral OSR browser for inert text. No URL, page script,
// handle, file or document contents are passed to the desktop renderer.
class SourceView : public CefClient {
 public:
  struct Events {
    std::function<void(bool)> loaded;
    std::function<void(int, int, const void*)> paint;
    std::function<void()> closed;
  };
  static CefRefPtr<SourceView> Create(std::string html, Events events);
  virtual void Start() = 0;
  virtual void Stop() = 0;
  virtual void Viewport(bool visible, int width, int height, bool focus) = 0;
  virtual CefRefPtr<CefBrowserHost> Host() = 0;
};
}  // namespace tao_browser
