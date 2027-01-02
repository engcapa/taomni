#include "page_source.h"
#include "include/cef_string_visitor.h"
#include <utility>

namespace tao_browser {
namespace {
class Visitor final : public CefStringVisitor {
 public:
  using Receive = std::function<void(const CefString&)>;
  explicit Visitor(Receive receive) : receive_(std::move(receive)) {}
  void Visit(const CefString& html) override {
    if (auto receive = std::exchange(receive_, {})) receive(html);
  }
 private:
  Receive receive_;
  IMPLEMENT_REFCOUNTING(Visitor);
};
}  // namespace

void PageSource::Committed(int document, const std::string& url) {
  Cancel(true);
  document_ = document;
  capture_.Commit(document, url);
}

void PageSource::LoadFailed() {
  Cancel(true);
  capture_.Reset();
  document_ = 0;
}

void PageSource::Viewport(int source, int width, int height, bool focused) {
  visible_ = source;
  width_ = width;
  height_ = height;
  focused_ = focused;
  if (view_) view_->Viewport(visible_ && visible_ == active_, width_, height_, focused_);
}

CefRefPtr<CefBrowserHost> PageSource::Host() {
  if (view_ && visible_ && visible_ == active_ && !pending_) return view_->Host();
  return nullptr;
}

void PageSource::Run(CefRefPtr<CefFrame> frame, const SourceCommand& command) {
  auto action = command.action;
  if (action == SourceAction::Close) {
    if (active_ == command.document) Cancel(true);
    return;
  }
  if (retired_ || !frame || !frame->IsValid() || command.document != document_) {
    if (command.request) reply_(ToolState::Stale, command.request, command.document);
    return;
  }
  if (action == SourceAction::Copy || action == SourceAction::SelectAll) {
    // Only the inert reader can receive either of these user gestures.
    if (auto host = Host(); host && host->GetBrowser()) {
      auto text = host->GetBrowser()->GetMainFrame();
      if (text && text->IsValid()) {
        if (action == SourceAction::Copy) text->Copy();
        else text->SelectAll();
      }
    }
    return;
  }
  if (pending_ || closing_ >= 4) return reply_(ToolState::Busy, command.request, command.document);
  active_ = document_;
  pending_ = command.request;
  reply_(ToolState::Reading, pending_, active_);
  Dismiss();
  dark_ = command.dark;
  if (action == SourceAction::Original || action == SourceAction::Snapshot) {
    original_ = action == SourceAction::Original;
    snapshot_.reset();
  } else {
    wrap_ = action == SourceAction::Wrap;
  }
  std::string text;
  auto result = capture_.Read(active_, original_, text);
  if (result != ToolState::Original && result != ToolState::Snapshot) return Complete(result);
  auto weak = weak_from_this();
  if (!CefPostDelayedTask(TID_UI, new UiAction([weak, id = pending_] {
        if (auto self = weak.lock(); self && self->pending_ == id) self->Complete(ToolState::Timeout);
      }), 10000)) return Complete(ToolState::SourceFailed);
  if (original_) return Present(std::move(text));
  if (snapshot_) return Present(snapshot_->Read());
  frame->GetSource(new Visitor([weak, id = pending_](const CefString& html) {
    if (auto self = weak.lock(); self && self->pending_ == id) self->Snapshot(id, html);
  }));
}

void PageSource::Snapshot(int request, const CefString& html) {
  if (retired_ || pending_ != request || active_ != document_) return;
  // CEF supplies an already allocated string. Bound our copy and the
  // UTF-8 representation independently without truncating either one.
  if (html.empty()) return Complete(ToolState::Empty);
  if (html.size() > SourceBytes::kDocument) return Complete(ToolState::TooLarge);
  auto text = html.ToString();
  snapshot_ = std::make_unique<SourceBytes>();
  if (!snapshot_->Append(text.data(), text.size())) return Complete(ToolState::TooLarge);
  Present(std::move(text));
}

void PageSource::Present(std::string utf8) {
  std::string html;
  switch (FormatSource(utf8, wrap_, dark_, html)) {
    case SourceResult::Empty: return Complete(ToolState::Empty);
    case SourceResult::TooLarge: return Complete(ToolState::TooLarge);
    case SourceResult::Encoding: return Complete(ToolState::Encoding);
    case SourceResult::Ok: break;
  }
  auto weak = weak_from_this();
  viewer_ = pending_;
  auto view = SourceView::Create(std::move(html), {
    [weak, id = viewer_](bool ok) {
      if (auto self = weak.lock(); self && self->pending_ == id) {
        self->Complete(ok ? (self->original_ ? ToolState::Original : ToolState::Snapshot)
                          : ToolState::SourceFailed);
      }
    },
    [weak, id = viewer_](int w, int h, const void* pixels) {
      if (auto self = weak.lock(); self && self->viewer_ == id && self->Host())
        self->paint_(w, h, pixels);
    },
    [self = shared_from_this(), id = viewer_] { self->Closed(id); },
  });
  view_ = view;
  view->Viewport(visible_ == active_, width_, height_, focused_);
  view->Start();
}

void PageSource::Complete(ToolState state) {
  auto request = std::exchange(pending_, 0);
  if (!request) return;
  if (state != ToolState::Original && state != ToolState::Snapshot) {
    snapshot_.reset();
    Dismiss();
  }
  if (!retired_) reply_(state, request, active_);
}

void PageSource::Dismiss() {
  if (auto old = std::exchange(view_, nullptr)) {
    viewer_ = 0;
    ++closing_;
    old->Stop();
  }
}

void PageSource::Closed(int request) {
  if (viewer_ == request) {
    viewer_ = 0;
    view_ = nullptr;
    if (pending_) Complete(ToolState::SourceFailed);
    else Cancel(true);
  } else {
    --closing_;
  }
  CheckDrained();
}

void PageSource::Cancel(bool notify) {
  if (pending_) Complete(ToolState::Stale);
  Dismiss();
  snapshot_.reset();
  wrap_ = false;
  if (notify && active_ && !retired_) reply_(ToolState::SourceClosed, 0, active_);
  active_ = 0;
}

void PageSource::CheckDrained() {
  if (retired_ && !closing_ && !view_) {
    if (auto done = std::exchange(done_, {})) done();
  }
}

void PageSource::Retire(std::function<void()> done) {
  retired_ = true;
  paint_ = {};
  Cancel(false);
  capture_.Reset();
  done_ = std::move(done);
  CheckDrained();
}
}  // namespace tao_browser
