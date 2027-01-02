#pragma once
#include "include/cef_client.h"
#include "context.h"
#include "downloads.h"
#include "page_tools.h"
#include "page_dialogs.h"
#include "media_access.h"

#include <cstdint>
#include <functional>
#include <memory>
#include <string>

namespace tao_browser {

struct SourceCommand;

// Native supervisor only. No callback is supplied by page JS, a URL or IPC
// payload. Request and auth checks run on the IO thread and must not block.
struct Services {
  std::shared_ptr<Context> request_context;
  std::function<bool()> current;
  std::function<bool(const std::string&, const std::string&, bool, bool)> request;
  std::function<bool(const std::string&, int, const std::string&, const std::string&,
                     CefRefPtr<CefAuthCallback>)> proxy_auth;
  std::function<void(uint64_t, const std::string&, bool, bool, bool)> navigation;
  std::function<void(uint64_t, int, int, const void*)> paint;
  std::function<void(const std::string&)> failure;
  std::function<void()> renderer_lost;
  std::function<void(int)> load_error;
  // Only the native session can receive these recovery markers.
  std::function<void(uint32_t)> checkpoint;
  std::function<void()> loaded;
  // Fixed cursor id only. No native handles, custom bitmaps or CSS cross the channel.
  std::function<void(int, int)> cursor;
  std::function<void(int, int, int, int, int, const std::string&)> menu;
  // A user-initiated request for another owned surface, never a CEF popup.
  std::function<void(int, bool, const std::string&)> new_tab;
  std::function<void(int, const std::string&)> address;
  DialogEvent dialog;
  std::function<void()> stay;
  std::function<bool()> first_renderer;
  std::function<void()> closed;
  std::function<bool(bool)> allow_unload;
  std::shared_ptr<const DownloadServices> downloads;
  bool chrome_transport = false;
  bool ordinary_web = false;
  bool web_downloads = false;
  int tool_flags = 0;
  ToolReply tool_reply;
  MediaEvent media_event;
  Capabilities tool_capabilities;
};

// All public calls are UI-thread only. One Page is bound to one native
// surface for its whole lifetime. The host discards it after OnBeforeClose.
class Page : public CefClient {
 public:
  static CefRefPtr<Page> Open(std::shared_ptr<Context> context,
                              std::shared_ptr<const Services> services);
  virtual void DialogDecision(const DialogAnswer& answer) = 0;
  virtual void MediaDecision(int request, int document, MediaChoice choice) = 0;
#if defined(_WIN32)
  virtual uintptr_t ToolWindow() const = 0;
#endif
  virtual void PageTool(const ToolRequest& request) = 0;
  virtual void SourceControl(const SourceCommand& command) = 0;
  virtual bool Navigate(const std::string& url) = 0;
  enum class Command { Back, Forward, Reload, Stop, FindNext, FindPrevious, EndFind, ZoomIn, ZoomOut, ZoomReset };
  virtual bool Execute(Command command, const CefString& text = {}) = 0;
  virtual bool Show(int width, int height, bool focused, int source = 0) = 0;
  virtual void Hide() = 0;
  virtual void Acknowledge(uint64_t frame) = 0;
  virtual void MenuAction(int token, int document, const std::string& action) = 0;
  virtual void Key(const CefKeyEvent& event) = 0;
  virtual void Pointer(const CefMouseEvent& event, cef_mouse_button_type_t button,
                       bool up, int clicks) = 0;
  virtual void Wheel(const CefMouseEvent& event, int dx, int dy) = 0;
  virtual void Compose(const CefString& text, int from, int to, bool commit) = 0;
  virtual bool Download(std::span<const uint8_t> body) = 0;
  virtual void Close(bool revoked) = 0;
};

}  // namespace tao_browser
