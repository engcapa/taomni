#pragma once
#include "include/cef_browser.h"
#include "include/cef_context_menu_handler.h"
#include <algorithm>
#include <climits>
#include <functional>
#include <string>
#include <utility>

namespace tao_browser {
inline int PageCursor(cef_cursor_type_t type) {
  // Use stable protocol values, independent of the CEF enum numbering.
  int shape = 0;
  switch (type) {
    case CT_POINTER: shape = 0; break;
    case CT_HAND: shape = 1; break;
    case CT_IBEAM: shape = 2; break;
    case CT_CROSS: shape = 3; break;
    case CT_HELP: shape = 4; break;
    case CT_WAIT: shape = 5; break;
    case CT_PROGRESS: shape = 6; break;
    case CT_GRAB: shape = 7; break;
    case CT_GRABBING: shape = 8; break;
    case CT_MOVE: shape = 9; break;
    case CT_NOTALLOWED: shape = 10; break;
    case CT_NODROP: shape = 11; break;
    case CT_COPY: shape = 12; break;
    case CT_ALIAS: shape = 13; break;
    case CT_CELL: shape = 14; break;
    case CT_VERTICALTEXT: shape = 15; break;
    case CT_ZOOMIN: shape = 16; break;
    case CT_ZOOMOUT: shape = 17; break;
    case CT_CONTEXTMENU: shape = 18; break;
    case CT_EASTRESIZE: shape = 19; break;
    case CT_WESTRESIZE: shape = 20; break;
    case CT_NORTHRESIZE: shape = 21; break;
    case CT_SOUTHRESIZE: shape = 22; break;
    case CT_NORTHEASTRESIZE: shape = 23; break;
    case CT_NORTHWESTRESIZE: shape = 24; break;
    case CT_SOUTHEASTRESIZE: shape = 25; break;
    case CT_SOUTHWESTRESIZE: shape = 26; break;
    case CT_NORTHSOUTHRESIZE: shape = 27; break;
    case CT_EASTWESTRESIZE: shape = 28; break;
    case CT_NORTHEASTSOUTHWESTRESIZE: shape = 29; break;
    case CT_NORTHWESTSOUTHEASTRESIZE: shape = 30; break;
    case CT_COLUMNRESIZE: shape = 31; break;
    case CT_ROWRESIZE: shape = 32; break;
    default: break;
  }
  return shape;
}

// Send exactly one editing operation to the focused CEF frame. The shell
// textarea is just an input sink. It never receives clipboard contents.
inline bool PageEditShortcut(CefRefPtr<CefBrowser> browser, const CefKeyEvent& event) {
#ifdef __APPLE__
  constexpr auto primary = EVENTFLAG_COMMAND_DOWN;
#else
  constexpr auto primary = EVENTFLAG_CONTROL_DOWN;
#endif
  if (event.modifiers != primary || !browser) return false;
  const int key = event.windows_key_code;
  if (key != 'C' && key != 'X' && key != 'V' && key != 'A') return false;
  auto frame = browser->GetFocusedFrame();
  if (!frame || !frame->IsValid()) return false;
  if (event.type == KEYEVENT_RAWKEYDOWN) {
    if (key == 'C') frame->Copy();
    if (key == 'X') frame->Cut();
    if (key == 'V') frame->Paste();
    if (key == 'A') frame->SelectAll();
  }
  return true;
}

class PageMenu {
 public:
  using PresentMenu = std::function<void(int, int, int, int, int, const std::string&)>;
  using Open = std::function<void(int, bool, const std::string&)>;

  void Reset() {
    frame_ = nullptr;
    document_ = 0;
    link_.clear();
    flags_ = 0;
  }

  void Present(CefRefPtr<CefFrame> frame, CefRefPtr<CefContextMenuParams> params,
               int document, std::string link, const PresentMenu& show) {
    Reset();
    if (token_ == INT_MAX) return;
    frame_ = frame;
    document_ = document;
    if (link.size() <= 8192) link_ = std::move(link);
    flags_ = params->GetEditStateFlags() & (CM_EDITFLAG_CAN_CUT | CM_EDITFLAG_CAN_COPY |
             CM_EDITFLAG_CAN_PASTE | CM_EDITFLAG_CAN_SELECT_ALL);
    if (!params->IsEditable()) flags_ &= ~(CM_EDITFLAG_CAN_CUT | CM_EDITFLAG_CAN_PASTE);
    show(++token_, document_, flags_, std::clamp(params->GetXCoord(), 0, 4095),
         std::clamp(params->GetYCoord(), 0, 4095), link_);
  }

  // Never take a URL, frame identifier, text or script from an edit request.
  // A menu reply is one-shot and cannot switch focus to an unrelated frame.
  void Run(CefRefPtr<CefBrowser> browser, int token, int document, const std::string& action,
           const Open& open) {
    if (token != token_ || document != document_ || !frame_) return;
    auto frame = std::exchange(frame_, nullptr);
    if (!frame->IsValid() || !frame->GetBrowser() || !frame->GetBrowser()->IsSame(browser)) return;
    if (action == "openLink") {
      if (open && !link_.empty()) open(document_, true, link_);
      return;
    }
    auto target = browser->GetFocusedFrame();
    if (!target || !target->IsValid() || target->GetIdentifier() != frame->GetIdentifier()) return;
    browser->GetHost()->SetFocus(true);
    if (action == "cut" && (flags_ & CM_EDITFLAG_CAN_CUT)) frame->Cut();
    if (action == "copy" && (flags_ & CM_EDITFLAG_CAN_COPY)) frame->Copy();
    if (action == "paste" && (flags_ & CM_EDITFLAG_CAN_PASTE)) frame->Paste();
    if (action == "selectAll" && (flags_ & CM_EDITFLAG_CAN_SELECT_ALL)) frame->SelectAll();
  }

 private:
  int token_ = 0, document_ = 0, flags_ = 0;
  std::string link_;
  CefRefPtr<CefFrame> frame_;
};
}  // namespace tao_browser
