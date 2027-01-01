#pragma once
#include "source_capture.h"
#include "source_text.h"
#include "source_view.h"
#include <memory>

namespace tao_browser {

enum class SourceAction { Original, Snapshot, Wrap, Unwrap, Copy, SelectAll, Close };
struct SourceCommand {
  SourceAction action;
  int document;
  int request = 0;
  bool dark = false;
};

class PageSource final : public std::enable_shared_from_this<PageSource> {
 public:
  using Paint = std::function<void(int, int, const void*)>;
  PageSource(bool retain, ToolReply reply, Paint paint)
      : capture_(retain), reply_(std::move(reply)), paint_(std::move(paint)) {}
  SourceCapture& Capture() { return capture_; }
  void Committed(int document, const std::string& url);
  void LoadFailed();
  void Run(CefRefPtr<CefFrame> frame, const SourceCommand& command);
  void Viewport(int source, int width, int height, bool focused);
  CefRefPtr<CefBrowserHost> Host();
  void Retire(std::function<void()> done);

 private:
  void Snapshot(int request, const CefString& html);
  void Present(std::string utf8);
  void Dismiss();
  void Closed(int request);
  void Complete(ToolState state);
  void Cancel(bool notify);
  void CheckDrained();

  SourceCapture capture_;
  ToolReply reply_;
  Paint paint_;
  std::function<void()> done_;
  CefRefPtr<SourceView> view_;
  std::unique_ptr<SourceBytes> snapshot_;
  int active_ = 0, document_ = 0, pending_ = 0, viewer_ = 0, closing_ = 0;
  int visible_ = 0, width_ = 800, height_ = 500;
  bool original_ = true, focused_ = false, wrap_ = false, dark_ = false, retired_ = false;
};
}  // namespace tao_browser
