#include "channel.h"
#include "page_source.h"
#include "include/cef_parser.h"
#include "include/cef_task.h"
#include <cstring>
#include <limits>
#include <utility>

namespace tao_browser {
namespace {
// Preserve the distinction between peer certificate errors, the
// configured proxy and an ordinary network failure. Fixed routes never
// retry on another transport after any of these responses.
constexpr int FailureCategory(int code) {
  if (code <= -200 && code >= -299) return 1;
  switch (code) {
    case ERR_TUNNEL_CONNECTION_FAILED:
    case ERR_PROXY_AUTH_UNSUPPORTED:
    case ERR_SOCKS_CONNECTION_FAILED:
    case ERR_SOCKS_CONNECTION_HOST_UNREACHABLE:
    case ERR_PROXY_AUTH_REQUESTED:
    case ERR_PROXY_CONNECTION_FAILED:
    case ERR_MANDATORY_PROXY_CONFIGURATION_FAILED:
    case ERR_PROXY_CERTIFICATE_INVALID:
    case ERR_PROXY_UNABLE_TO_CONNECT_TO_DESTINATION:
    case ERR_PROXY_AUTH_REQUESTED_WITH_NO_CONNECTION:
    case ERR_NO_SUPPORTED_PROXIES:
    case ERR_PROXY_HTTP_1_1_REQUIRED:
      return 2;
    default:
      return 3;
  }
}
static_assert(FailureCategory(ERR_CERT_AUTHORITY_INVALID) == 1);
static_assert(FailureCategory(ERR_SOCKS_CONNECTION_FAILED) == 2);
static_assert(FailureCategory(ERR_TUNNEL_CONNECTION_FAILED) == 2);
static_assert(FailureCategory(ERR_INTERNET_DISCONNECTED) == 3);

void Store(uint8_t* out, uint32_t value) {
  for (int i = 0; i < 4; ++i) out[i] = static_cast<uint8_t>(value >> (8 * i));
}
std::string Origin(const std::string& url) {
  CefURLParts parts;
  if (!CefParseURL(url, parts)) return {};
  const auto scheme = CefString(&parts.scheme).ToString();
  if (scheme != "https" && scheme != "http") return {};
  return CefString(&parts.origin).ToString();
}

using Dict = CefRefPtr<CefDictionaryValue>;
int Number(const Dict& d, const char* key, int fallback = -1) {
  return d->GetType(key) == VTYPE_INT ? d->GetInt(key) : fallback;
}
bool Bool(const Dict& d, const char* key) { return d->GetType(key) == VTYPE_BOOL; }
uint32_t Flags(int mask) {
  return ((mask & 1) ? EVENTFLAG_SHIFT_DOWN : 0) |
         ((mask & 2) ? EVENTFLAG_CONTROL_DOWN : 0) |
         ((mask & 4) ? EVENTFLAG_ALT_DOWN : 0) |
         ((mask & 8) ? EVENTFLAG_COMMAND_DOWN : 0);
}
}  // namespace

std::shared_ptr<Channel> Channel::Attach(std::shared_ptr<Context> context,
    Services services, Endpoint endpoint, std::string destination) {
  if (!CefCurrentlyOn(TID_UI) || !endpoint.send || !endpoint.disconnect ||
      !endpoint.revision_current || !services.closed || !services.navigation ||
      !services.current || !services.current() || destination.size() > 8192 ||
      Origin(destination).empty()) return nullptr;
  auto channel = std::shared_ptr<Channel>(new Channel(std::move(endpoint)));
  channel->initial_ = std::move(destination);
  std::weak_ptr<Channel> weak = channel;
  channel->tool_flags_ = services.tool_flags;
  if (services.ordinary_web) {
    services.renderer_lost = [weak] {
      if (auto self = weak.lock()) self->renderer_lost_ = true;
    };
  }
  // Read back the bound CEF context. Byte two is reserved for the
  // supervisor's independent sandbox attestation on the outbound socket.
  const int protocol = kToolVersion | (services.chrome_transport ? 0x200 : 0x100);
  services.tool_capabilities = [weak, protocol](int flags, int document) {
    if (auto self = weak.lock(); self && !self->closed_ &&
        !self->Emit(6, document, flags, protocol, nullptr, 0)) self->Shutdown();
  };
  services.menu = [weak](int token, int document, int flags, int x, int y, const std::string& link) {
    if (auto self = weak.lock(); self && self->visible_ && !self->closed_) {
      std::vector<uint8_t> bytes(4 + link.size());
      Store(bytes.data(), static_cast<uint32_t>(x) | (static_cast<uint32_t>(y) << 16));
      if (!link.empty()) std::memcpy(bytes.data() + 4, link.data(), link.size());
      if (!self->Emit(16, token, flags, document, bytes.data(), bytes.size())) self->Shutdown();
    }
  };
  services.cursor = [weak](int document, int shape) {
    if (auto self = weak.lock(); self && self->visible_ && !self->closed_ &&
        !self->Emit(11, 0, shape, document, nullptr, 0)) self->Shutdown();
  };
  services.address = [weak](int document, const std::string& address) {
    if (auto self = weak.lock(); self && !self->closed_ &&
        !self->Emit(14, 0, 0, document, address.data(), address.size())) self->Shutdown();
  };
  services.dialog = [weak](int request, int document, int code, const std::string& body) {
    if (auto self = weak.lock(); self && !self->closed_ &&
        !self->Emit(13, request, code, document, body.data(), body.size())) self->Shutdown();
  };
  services.stay = [weak] {
    if (auto self = weak.lock(); self && !self->closed_) self->Reject();
  };
  services.new_tab = [weak](int document, bool background, const std::string& address) {
    if (auto self = weak.lock(); self && self->visible_ && !self->closed_ &&
        !self->Emit(10, 0, background ? 1 : 0, document, address.data(), address.size()))
      self->Shutdown();
  };
  services.media_event = [weak](int kind, int request, int document, int code,
                                const std::string& origins) {
    if (auto self = weak.lock(); self && !self->closed_ &&
        !self->Emit(static_cast<uint8_t>(kind), request, code, document,
                    origins.data(), origins.size())) self->Shutdown();
  };
  services.tool_reply = [weak](ToolState state, int request, int document) {
    auto self = weak.lock();
    if (!self || self->closed_) return;
    // Only the authenticated native supervisor sees this HWND. The browser
    // process cannot activate its popup while Core owns the foreground.
    uint64_t target = 0;
#if defined(_WIN32)
    if (state == ToolState::Open && self->page_) target = self->page_->ToolWindow();
#endif
    if (!self->Emit(7, request, static_cast<int>(state), document,
                    target ? &target : nullptr, target ? sizeof(target) : 0)) self->Shutdown();
  };
  services.paint = [weak](uint64_t frame, int w, int h, const void* data) {
    if (auto self = weak.lock()) {
      if (!data || w < 1 || h < 1 || w > 4096 || h > 4096 ||
          !self->Emit(1, frame, w, h, data, static_cast<size_t>(w) * h * 4))
        self->Shutdown();
    }
  };
  services.navigation = [weak, notify = std::move(services.navigation)](
      uint64_t id, const std::string& url, bool loading, bool back, bool forward) {
    notify(id, url, loading, back, forward);
    if (auto self = weak.lock(); self && !self->closed_) {
      if (!url.empty()) self->origin_ = Origin(url);
      const int flags = int(loading) | (int(back) << 1) | (int(forward) << 2);
      if (!self->Emit(2, 0, flags, 0, self->origin_.data(), self->origin_.size()))
        self->Shutdown();
    }
  };
  // Only the installed engine opts into navigation outcomes. Send a
  // bounded category on the originating surface, never the failing URL.
  if (services.load_error) {
    services.load_error = [weak, notify = std::move(services.load_error)](int code) {
      notify(code);
      const int category = FailureCategory(code);
      if (auto self = weak.lock(); self && !self->closed_ &&
          !self->Emit(5, 0, category, 0, nullptr, 0)) self->Shutdown();
    };
    services.loaded = [weak] {
      if (auto self = weak.lock(); self && !self->closed_ &&
          !self->Emit(5, 0, 0, 0, nullptr, 0)) self->Shutdown();
    };
  }
  services.allow_unload = [weak, decide = std::move(services.allow_unload)](bool reload) {
    const bool accepted = decide && decide(reload);
    if (!accepted) {
      if (auto self = weak.lock()) self->Reject();
    }
    return accepted;
  };
  services.closed = [weak, notify = std::move(services.closed)] {
    if (auto self = weak.lock()) {
      self->page_ = nullptr;
      if (!self->closed_) {
        self->Emit(self->renderer_lost_ ? 12 : 3, 0, 0, 0, nullptr, 0);
        self->closed_ = true;
        self->endpoint_.disconnect();
      }
    }
    notify();
  };
  channel->page_ = Page::Open(std::move(context), std::make_shared<Services>(std::move(services)));
  if (!channel->page_ || channel->closed_) {
    channel->Shutdown();
    return nullptr;
  }
  return channel;
}

// 28-byte little-endian header followed by BGRA bytes or a UTF-8 origin.
// send must take ownership before returning from the CEF paint callback.
bool Channel::Emit(uint8_t kind, uint64_t frame, int w, int h, const void* data, size_t size) {
  if (closed_ || sent_ == UINT32_MAX || size > 4096u * 4096u * 4u) return false;
  std::vector<uint8_t> bytes(28 + size);
  bytes[0] = 'T';
  bytes[1] = 'B';
  bytes[2] = 1;
  bytes[3] = kind;
  Store(bytes.data() + 4, ++sent_);
  Store(bytes.data() + 8, viewport_);
  Store(bytes.data() + 12, w);
  Store(bytes.data() + 16, h);
  Store(bytes.data() + 20, static_cast<uint32_t>(frame));
  Store(bytes.data() + 24, static_cast<uint32_t>(frame >> 32));
  if (size) std::memcpy(bytes.data() + 28, data, size);
  return endpoint_.send(std::move(bytes));
}
void Channel::Reject() {
  if (!Emit(4, 0, 0, 0, nullptr, 0)) Shutdown();
}
bool Channel::Download(std::span<const uint8_t> body) {
  return CefCurrentlyOn(TID_UI) && !closed_ && page_ && page_->Download(body);
}

void Channel::Shutdown() {
  if (closed_) return;
  closed_ = true;
  if (auto page = page_) page->Close(true);
  endpoint_.disconnect();
}

bool Channel::Drain(uint32_t last) {
  if (!closed_ || !AwaitingDrain() || last != received_) return false;
  drained_ = true;
  return true;
}

bool Channel::Receive(std::span<const uint8_t> bytes) {
  if (!CefCurrentlyOn(TID_UI) || ((closed_ || !page_) && !AwaitingDrain())) return false;
  if (!bytes.empty() && bytes.size() <= 65536) {
    auto parsed = CefParseJSON(bytes.data(), bytes.size(), JSON_PARSER_RFC);
    if (parsed && parsed->GetType() == VTYPE_DICTIONARY && Dispatch(parsed->GetDictionary()))
      return true;
  }
  Shutdown();
  return false;
}

bool Channel::Dispatch(Dict d) {
  const int seq = Number(d, "sequence"), view = Number(d, "viewport");
  if (seq < 1 || view < 0 || static_cast<uint32_t>(seq) != received_ + 1) return false;
  ++received_;
  const auto kind = d->GetString("kind").ToString();
  if (renderer_lost_) {
    // The paired host already validated this command for this specific
    // surface. Drain only the in-flight sequence up to its private receipt.
    // No command is ever dispatched to a closed or replacement page.
    if (drained_) return false;
    if (kind == "visibility") {
      if (!Bool(d, "visible") || static_cast<uint32_t>(view) != viewport_ + 1) return false;
      ++viewport_;
      return true;
    }
    if (kind == "pageTool") return view > 0 && static_cast<uint32_t>(view) <= viewport_;
    if (kind != "sourceControl" && kind != "dialogDecision" && kind != "mediaDecision" &&
        kind != "ack" && kind != "close" && kind != "menuAction" && kind != "navigate" &&
        kind != "command" && kind != "focus" && kind != "ime" && kind != "key" &&
        kind != "wheel" && kind != "pointer") return false;
    return static_cast<uint32_t>(view) == viewport_;
  }
  if (kind == "visibility") {
    if (static_cast<uint32_t>(view) != viewport_ + 1 || !Bool(d, "visible")) return false;
    ++viewport_;
    visible_ = d->GetBool("visible");
    source_ = d->HasKey("source") ? Number(d, "source") : 0;
    if (source_ < 0 || (source_ && (!visible_ || !(tool_flags_ & kSource)))) return false;
    if (!visible_) {
      focused_ = false;
      page_->Hide();
      return true;
    }
    width_ = Number(d, "width");
    height_ = Number(d, "height");
    if (!page_->Show(width_, height_, focused_, source_)) return false;
    if (!initial_.empty()) return page_->Navigate(std::exchange(initial_, {}));
    return true;
  }
  if (kind == "pageTool") return DispatchTool(d, view);
  if (static_cast<uint32_t>(view) != viewport_) return false;
  if (kind == "sourceControl") return DispatchSource(d);
  if (kind == "dialogDecision") {
    const int request = Number(d, "request"), document = Number(d, "document");
    if (request < 1 || document < 0 || d->GetSize() != 9 || !Bool(d, "accept")) return false;
    for (const auto* key : {"text", "username", "password"}) {
      if (d->GetType(key) != VTYPE_STRING || d->GetString(key).size() > 2048) return false;
    }
    page_->DialogDecision({request, document, d->GetBool("accept"), d->GetString("text"),
                           d->GetString("username"), d->GetString("password")});
    return true;
  }
  if (kind == "mediaDecision") {
    const int request = Number(d, "request"), document = Number(d, "document");
    if (!(tool_flags_ & kDevices) || d->GetSize() != 6 || request < 1 || document < 1) return false;
    const auto action = d->GetString("action");
    MediaChoice choice;
    if (action == "deny") choice = MediaChoice::Deny;
    else if (action == "block") choice = MediaChoice::Block;
    else if (action == "allowOnce") choice = MediaChoice::AllowOnce;
    else if (action == "allowSession") choice = MediaChoice::AllowSession;
    else if (action == "shareDesktop") choice = MediaChoice::ShareDesktop;
    else if (action == "revoke") choice = MediaChoice::Revoke;
    else return false;
    page_->MediaDecision(request, document, choice);
    return true;
  }
  if (kind == "ack") {
    const int frame = Number(d, "frame");
    if (frame <= 0) return false;
    page_->Acknowledge(static_cast<uint64_t>(frame));
    return true;
  }
  if (kind == "close") {
    if (!Bool(d, "force")) return false;
    page_->Close(d->GetBool("force"));
    return true;
  }
  if (!visible_) return false;
  if (kind == "menuAction") {
    const auto action = d->GetString("action").ToString();
    const int token = Number(d, "token"), document = Number(d, "document");
    if (d->GetSize() != 6 || token < 1 || document < 1 ||
        (action != "cut" && action != "copy" && action != "paste" &&
         action != "selectAll" && action != "openLink")) return false;
    if (!source_) page_->MenuAction(token, document, action);
    return true;
  }
  if (kind == "navigate") {
    int revision = Number(d, "revision");
    if (revision < 0 || !endpoint_.revision_current(revision)) return false;
    return page_->Navigate(d->GetString("address").ToString());
  }
  if (kind == "command") {
    auto action = d->GetString("action").ToString();
    using C = Page::Command;
    if (action == "back") return page_->Execute(C::Back);
    if (action == "forward") return page_->Execute(C::Forward);
    if (action == "reload") return page_->Execute(C::Reload);
    if (action == "stop") return page_->Execute(C::Stop);
    if (action == "find") return page_->Execute(C::FindNext, d->GetString("text"));
    if (action == "findPrevious") return page_->Execute(C::FindPrevious, d->GetString("text"));
    if (action == "zoomIn") return page_->Execute(C::ZoomIn);
    if (action == "zoomOut") return page_->Execute(C::ZoomOut);
    if (action == "zoomReset") return page_->Execute(C::ZoomReset);
    if (action == "endFind") return page_->Execute(C::EndFind);
    return false;
  }
  if (kind == "focus" && Bool(d, "focused")) {
    focused_ = d->GetBool("focused");
    return page_->Show(width_, height_, focused_, source_);
  }
  if (kind == "ime" && focused_ && Bool(d, "commit") && d->GetType("text") == VTYPE_STRING) {
    auto text = d->GetString("text");
    if (text.size() > 8192) return false;
    int end = static_cast<int>(text.size());
    page_->Compose(text, end, end, d->GetBool("commit"));
    return true;
  }
  if (kind == "key" && focused_ && Bool(d, "down")) {
    int vk = Number(d, "keyCode"), mods = Number(d, "modifiers");
    if (vk < 1 || vk > 255 || mods < 0 || mods > 15) return false;
    CefKeyEvent key;
    key.type = d->GetBool("down") ? KEYEVENT_RAWKEYDOWN : KEYEVENT_KEYUP;
    key.windows_key_code = vk;
    key.modifiers = Flags(mods);
    page_->Key(key);
    return true;
  }
  CefMouseEvent mouse;
  const int keys = Number(d, "modifiers", 0), buttons = Number(d, "buttons", 0);
  if (keys < 0 || keys > 15 || buttons < 0 || buttons > 7) return false;
  mouse.modifiers = Flags(keys) | ((buttons & 1) ? EVENTFLAG_LEFT_MOUSE_BUTTON : 0) |
                   ((buttons & 2) ? EVENTFLAG_RIGHT_MOUSE_BUTTON : 0) |
                   ((buttons & 4) ? EVENTFLAG_MIDDLE_MOUSE_BUTTON : 0);
  mouse.x = Number(d, "x");
  mouse.y = Number(d, "y");
  if (mouse.x < 0 || mouse.y < 0 || mouse.x >= width_ || mouse.y >= height_) return false;
  if (kind == "wheel") {
    int dx = Number(d, "dx", INT_MIN), dy = Number(d, "dy", INT_MIN);
    if (dx < -65536 || dx > 65536 || dy < -65536 || dy > 65536) return false;
    page_->Wheel(mouse, dx, dy);
    return true;
  }
  if (kind != "pointer") return false;
  auto action = d->GetString("action").ToString();
  int button = Number(d, "button");
  if (button < 0 || button > 2 || (action != "move" && action != "down" && action != "up"))
    return false;
  const int count = Number(d, "clicks", action == "move" ? 0 : 1);
  if (action == "move" ? count != 0 : count < 1 || count > 3) return false;
  page_->Pointer(mouse, button == 0 ? MBT_LEFT : button == 1 ? MBT_MIDDLE : MBT_RIGHT,
                 action == "up", count);
  return true;
}

bool Channel::DispatchSource(Dict d) {
  auto action = d->GetString("action").ToString();
  int document = Number(d, "document");
  if (!(tool_flags_ & kSource) || document <= 0) return false;
  SourceCommand command{SourceAction::Close, document};
  if (action == "close" || action == "copy" || action == "selectAll") {
    if (d->GetSize() != 5) return false;
    if (action == "copy") command.action = SourceAction::Copy;
    if (action == "selectAll") command.action = SourceAction::SelectAll;
  } else {
    command.request = Number(d, "request");
    if (d->GetSize() != 7 || !Bool(d, "dark") || last_request_ == INT_MAX ||
        command.request != last_request_ + 1) return false;
    last_request_ = command.request;
    command.dark = d->GetBool("dark");
    if (action == "original") command.action = SourceAction::Original;
    else if (action == "snapshot") command.action = SourceAction::Snapshot;
    else if (action == "wrap") command.action = SourceAction::Wrap;
    else if (action == "unwrap") command.action = SourceAction::Unwrap;
    else return false;
  }
  page_->SourceControl(command);
  return true;
}

bool Channel::DispatchTool(Dict d, int view) {
  const auto action = d->GetString("action").ToString();
  const int request = Number(d, "request"), document = Number(d, "document");
  if (!(tool_flags_ & (action == "viewSource" ? kSource : kDevTools)) ||
      last_request_ == INT_MAX || request != last_request_ + 1 || document <= 0 ||
      view <= 0 || static_cast<uint32_t>(view) > viewport_) return false;
  ToolRequest tool{Tool::Show, request, document, {}};
  if (action == "inspectElement") {
    tool.action = Tool::Inspect;
    tool.point = CefPoint(Number(d, "x"), Number(d, "y"));
    tool.frame = Number(d, "frame");
    if (d->GetSize() != 9 || tool.point.x < 0 || tool.point.y < 0 ||
        tool.point.x >= 4096 || tool.point.y >= 4096 || tool.frame <= 0) return false;
  } else {
    if (d->GetSize() != 6) return false;
    if (action == "toggleDevTools") tool.action = Tool::Toggle;
    else if (action == "closeDevTools") tool.action = Tool::Close;
    else if (action == "viewSource") tool.action = Tool::Source;
    else if (action != "showDevTools") return false;
  }
  last_request_ = request;
  if (!visible_ || static_cast<uint32_t>(view) != viewport_) {
    return Emit(7, request, static_cast<int>(ToolState::Stale), document, nullptr, 0);
  }
  page_->PageTool(tool);
  return true;
}
}  // namespace tao_browser
