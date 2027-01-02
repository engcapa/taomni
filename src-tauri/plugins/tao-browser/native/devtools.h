#pragma once
#include "context.h"
#include "page_tools.h"
#include "views_dock.h"
#include <memory>

namespace tao_browser {

// Owned by one Page, on the UI thread. Neither URL nor tab order identifies
// the target. Retain a closing popup until its own OnBeforeClose.
class DevTools final : public std::enable_shared_from_this<DevTools> {
 public:
  DevTools(ToolReply reply, bool private_page, std::shared_ptr<Context> context,
           std::function<bool()> current)
      : reply_(std::move(reply)), private_(private_page), context_(std::move(context)),
        current_(std::move(current)) {}
  void Run(CefRefPtr<CefBrowser> page, const ToolRequest& request, CefRefPtr<ViewsDock> dock);
  void Prepare(CefRefPtr<CefClient>& client, CefBrowserSettings& settings, bool* use_default);
#if defined(_WIN32)
  uintptr_t ForegroundTarget() const;
#endif
  void Background();
  void Committed(int document, const std::string& url);
  void Retire(std::function<void()> done);

 private:
  class Client;
  void Created(CefRefPtr<CefBrowser> browser, int request);
  void CheckVisible(int request, int attempts);
  void CheckClosing(int request);
  void Closed(CefRefPtr<CefBrowser> browser);
  void Finish(ToolState state);
  void Label();
  ToolReply reply_;
  const bool private_;
  const std::shared_ptr<Context> context_;
  const std::function<bool()> current_;
  DevToolsNavigation::Permit launch_;
  bool loaded_ = false;
  std::function<void()> done_;
  CefRefPtr<CefBrowser> popup_;
  CefRefPtr<ViewsDock> dock_;
  std::string origin_;
  ToolState state_ = ToolState::Closed;
  int document_ = 0, pending_ = 0, issued_ = 0;
  bool retired_ = false;
};
}  // namespace tao_browser
