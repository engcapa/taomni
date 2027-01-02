#include "page_dialogs.h"
#include "page_tools.h"
#include "include/cef_parser.h"
#include <climits>
#include <utility>

namespace tao_browser {
namespace {
// Chromium supplies both the challenge URL and the challenger. Verify both
// before displaying the actual canonical origin in trusted chrome.
std::string Origin(const CefString& url, const std::string& host = {}, int port = 0) {
  CefURLParts parts;
  if (!CefParseURL(url, parts) || !CefString(&parts.username).empty() ||
      !CefString(&parts.password).empty()) return {};
  const auto scheme = CefString(&parts.scheme).ToString();
  if (scheme != "http" && scheme != "https") return {};
  if (!host.empty()) {
    const auto domain = CefString(&parts.host).ToString();
    const auto number = CefString(&parts.port).ToString();
    const auto effective = number.empty() ? (scheme == "http" ? "80" : "443") : number;
    if ((domain != host && domain != "[" + host + "]") || effective != std::to_string(port)) return {};
  }
  auto origin = CefString(&parts.origin).ToString();
  if (origin.ends_with('/')) origin.pop_back();
  return origin.size() <= 512 ? origin : std::string{};
}

CefString Short(const CefString& value, size_t limit) {
  if (value.size() <= limit) return value;
  auto text = value.ToString16();
  text.resize(limit - 1);
  if (!text.empty() && text.back() >= 0xd800 && text.back() <= 0xdbff) text.pop_back();
  text.push_back(u'…');
  return CefString(text);
}
}  // namespace

void PageDialogs::Bind(const CefString& url, int document) {
  ++generation_;
  Cancel();
  origin_ = Origin(url);
  document_ = document;
}

bool PageDialogs::Ask(Pending prompt, const std::string& origin, const CefString& message,
                      const CefString& initial) {
  if (pending_ || last_ == INT_MAX || origin.empty()) return false;
  auto dict = CefDictionaryValue::Create();
  dict->SetString("origin", origin);
  dict->SetString("message", Short(message, 4096));
  dict->SetString("initial", Short(initial, 2048));
  auto value = CefValue::Create();
  value->SetDictionary(dict);
  const auto body = CefWriteJSON(value, JSON_WRITER_DEFAULT).ToString();
  if (body.empty() || body.size() > 65536) return false;
  prompt.request = ++last_;
  pending_ = prompt;
  emit_(prompt.request, prompt.document, prompt.kind, body);
  return true;
}

bool PageDialogs::Script(const CefString& url, cef_jsdialog_type_t type,
    const CefString& message, const CefString& initial, CefRefPtr<CefJSDialogCallback> callback) {
  if (!document_ || Origin(url) != origin_) return false;
  Kind kind;
  switch (type) {
    case JSDIALOGTYPE_ALERT: kind = Alert; break;
    case JSDIALOGTYPE_CONFIRM: kind = Confirm; break;
    case JSDIALOGTYPE_PROMPT: kind = Prompt; break;
    default: return false;
  }
  return Ask({0, document_, kind, callback, nullptr}, origin_, message,
             kind == Prompt ? initial : CefString{});
}

bool PageDialogs::Leave(const CefString& url, int document, bool reload,
                        CefRefPtr<CefJSDialogCallback> callback) {
  // Never present a site's custom unload text as a host warning.
  return document && Ask({0, document, reload ? Reload : LeavePage, callback, nullptr},
                         Origin(url), {}, {});
}

bool PageDialogs::Authenticate(const CefString& url, const CefString& host, int port,
    const CefString& realm, const CefString& scheme, CefRefPtr<CefAuthCallback> callback,
    std::function<bool()> interactive) {
  const auto generation = generation_.load();
  if (host.empty() || port < 1 || port > 65535 || !callback) return false;
  const auto origin = Origin(url, host.ToString(), port);
  if (origin.empty() || (scheme != "basic" && scheme != "digest" &&
                         scheme != "ntlm" && scheme != "negotiate")) return false;
  return CefPostTask(TID_UI, new UiAction([weak = weak_from_this(), generation, origin,
      realm = Short(realm, 512), callback, interactive = std::move(interactive)] {
    const auto self = weak.lock();
    if (!self || generation != self->generation_.load() || !interactive() ||
        origin != self->origin_ ||
        !self->Ask({0, self->document_, Login, nullptr, callback}, origin, realm, {}))
      callback->Cancel();
  }));
}

void PageDialogs::Cancel(bool javascript_only) {
  if (!javascript_only) ++generation_;
  if (pending_ && (!javascript_only || pending_->script)) Finish(false, nullptr);
}

void PageDialogs::Reply(const DialogAnswer& answer, bool interactive) {
  if (!pending_ || answer.request != pending_->request || answer.document != pending_->document) return;
  Finish(interactive && answer.accept, &answer);
}

void PageDialogs::Finish(bool accept, const DialogAnswer* answer) {
  const auto prompt = *std::exchange(pending_, std::nullopt);
  // Retire the ID before running a callback. Continue can synchronously
  // reset this dialog or cause another challenge on the same surface.
  emit_(prompt.request, prompt.document, 0, {});
  if (prompt.auth) {
    if (accept && answer) prompt.auth->Continue(answer->username, answer->password);
    else prompt.auth->Cancel();
  } else {
    if (!accept && (prompt.kind == LeavePage || prompt.kind == Reload)) veto_();
    prompt.script->Continue(accept, accept && answer && prompt.kind == Prompt ? answer->text : CefString{});
  }
}

}  // namespace tao_browser
