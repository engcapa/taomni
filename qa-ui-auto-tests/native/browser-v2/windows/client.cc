// Isolated Windows CEF control window. Only the compiled fixture is reachable.
#include "include/cef_app.h"
#include "include/cef_browser.h"
#include "include/cef_client.h"
#include "include/cef_parser.h"
#include "include/cef_sandbox_win.h"
#include "include/cef_version.h"

#include <cstring>
#include <string>

#include "control.h"

#if !defined(CEF_USE_BOOTSTRAP) || !defined(_M_X64) || CEF_API_VERSION != 15800
#error "Windows CEF QA requires the pinned x64 sandbox bootstrap and stable API"
#endif

namespace {

bool Matches(const char* actual, const char* expected) {
  return actual && std::strcmp(actual, expected) == 0;
}

bool Compatible(const cef_version_info_t* version) {
  return version && version->size == sizeof(*version) &&
         !version->libcef_path && !version->installer_error_code &&
         version->cef_version_major == CEF_VERSION_MAJOR &&
         version->cef_version_minor == CEF_VERSION_MINOR &&
         version->cef_version_patch == CEF_VERSION_PATCH &&
         version->cef_commit_number == CEF_COMMIT_NUMBER &&
         version->chrome_version_major == CHROME_VERSION_MAJOR &&
         version->chrome_version_minor == CHROME_VERSION_MINOR &&
         version->chrome_version_build == CHROME_VERSION_BUILD &&
         version->chrome_version_patch == CHROME_VERSION_PATCH &&
         !std::memcmp(version->sandbox_compat_hash, CEF_SANDBOX_COMPAT_HASH, 17) &&
         Matches(cef_api_hash(CEF_API_VERSION, 0), CEF_API_HASH_PLATFORM) &&
         Matches(cef_api_hash(CEF_API_VERSION, 2), CEF_COMMIT_HASH) &&
         Matches(cef_api_hash(CEF_API_VERSION, 3), CEF_SANDBOX_COMPAT_HASH) &&
         Matches(cef_version_full(), CEF_VERSION) &&
         cef_api_version() == CEF_API_VERSION;
}

const char kFixture[] = R"HTML(<!doctype html><html lang="en">
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy"
 content="default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
<title>Waiting for paint</title>
<style>
html {background:#173756;color:white;font:19px 'Segoe UI',sans-serif}
body {margin:0;padding:62px 9%} h1 {margin:0 0 10px;font-size:36px}
p {color:#ccdeee} button,input {padding:12px;font:inherit;border:0;border-radius:6px}
button {background:#5de1bf;color:#143655;cursor:pointer}
</style>
<h1>Taomni Browser</h1>
<p>Isolated Windows CEF fixture</p>
<input id="text" placeholder="Type here" aria-label="Text input">
<button id="change">Change color</button>
<script>
let seq=0;
function paint() {
  document.documentElement.style.background = seq%2 ? '#733753' : '#173756';
  document.title = 'Taomni QA frame ' + seq;
}
document.getElementById('change').onclick = () => { ++seq; paint() };
requestAnimationFrame(() => requestAnimationFrame(paint));
</script></html>)HTML";

class Client final : public CefApp,
                     public CefBrowserProcessHandler,
                     public CefClient,
                     public CefLifeSpanHandler,
                     public CefLoadHandler,
                     public CefDisplayHandler,
                     public CefRequestHandler,
                     public CefTask {
 public:
  explicit Client(qa::Control& control) : control_(control) {}

  CefRefPtr<CefBrowserProcessHandler> GetBrowserProcessHandler() override {
    return this;
  }
  CefRefPtr<CefLifeSpanHandler> GetLifeSpanHandler() override { return this; }
  CefRefPtr<CefLoadHandler> GetLoadHandler() override { return this; }
  CefRefPtr<CefDisplayHandler> GetDisplayHandler() override { return this; }
  CefRefPtr<CefRequestHandler> GetRequestHandler() override { return this; }

  void OnBeforeCommandLineProcessing(const CefString& process_type,
                                     CefRefPtr<CefCommandLine> args) override {
    if (process_type.empty()) {
      args->AppendSwitch("disable-background-networking");
      args->AppendSwitch("disable-component-update");
      args->AppendSwitch("no-first-run");
      args->AppendSwitch("no-proxy-server");
      args->AppendSwitchWithValue("host-resolver-rules", "MAP * ~NOTFOUND");
    }
  }

  void OnContextInitialized() override {
    fixture_ = "data:text/html;base64," +
               CefBase64Encode(kFixture, sizeof(kFixture) - 1).ToString();
    CefWindowInfo window;
    window.SetAsPopup(nullptr, "Taomni CEF QA");
    window.runtime_style = CEF_RUNTIME_STYLE_ALLOY;
    window.bounds = CefRect(80, 80, 800, 500);
    CefBrowserSettings settings;
    if (!CefBrowserHost::CreateBrowser(window, this, "about:blank", settings,
                                       nullptr, nullptr)) {
      control_.Send("create-error");
      CefQuitMessageLoop();
    }
  }

  bool OnBeforePopup(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, int,
                     const CefString&, const CefString&, CefLifeSpanHandler::WindowOpenDisposition,
                     bool, const CefPopupFeatures&, CefWindowInfo&,
                     CefRefPtr<CefClient>&, CefBrowserSettings&,
                     CefRefPtr<CefDictionaryValue>&, bool*) override {
    return true;
  }

  bool OnBeforeBrowse(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame> frame,
                      CefRefPtr<CefRequest> request, bool, bool redirect) override {
    const auto url = request->GetURL().ToString();
    return redirect || !frame->IsMain() ||
           (url != "about:blank" && (!released_ || url != fixture_));
  }

  CefRefPtr<CefResourceRequestHandler> GetResourceRequestHandler(
      CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, CefRefPtr<CefRequest> request,
      bool, bool download, const CefString&, bool& disable) override {
    const auto url = request->GetURL().ToString();
    if (download || (url != fixture_ && url != "about:blank")) {
      disable = true;
    }
    return nullptr;
  }

  void OnAfterCreated(CefRefPtr<CefBrowser> browser) override {
    browser_ = browser;
    const auto hwnd = browser->GetHost()->GetWindowHandle();
    control_.Send("window " + std::to_string(reinterpret_cast<uintptr_t>(hwnd)));
    Execute();
  }

  void OnLoadEnd(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame> frame, int) override {
    if (frame->IsMain()) {
      const auto url = frame->GetURL().ToString();
      if (url == "about:blank") {
        blank_ = control_.Send("blank");
      } else if (url == fixture_ && released_) {
        loaded_ = control_.Send("loaded");
      }
    }
  }

  void OnTitleChange(CefRefPtr<CefBrowser>, const CefString& title) override {
    if (released_ && title == "Taomni QA frame 0") {
      painted_ = control_.Send("script-ready");
    }
  }

  void OnRenderProcessTerminated(CefRefPtr<CefBrowser>, TerminationStatus,
                                 int code, const CefString&) override {
    control_.Send("renderer-exit " + std::to_string(code));
    Close(false);
  }

  void OnLoadError(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, ErrorCode code,
                   const CefString&, const CefString&) override {
    control_.Send("load-error " + std::to_string(code));
    Close(false);
  }

  void Execute() override {
    if (closing_ || !browser_) {
      return;
    }
    const char command = control_.Poll();
    if (command == 'F' && blank_ && !released_) {
      released_ = true;
      browser_->GetMainFrame()->LoadURL(fixture_);
    } else if (command == 'Q') {
      Close(loaded_ && painted_);
    } else if (command != 0) {
      Close(false);
    }
    if (!closing_ && !CefPostDelayedTask(TID_UI, this, 10)) {
      Close(false);
    }
  }

  void OnBeforeClose(CefRefPtr<CefBrowser>) override {
    closing_ = true;
    browser_ = nullptr;
    closed_ = control_.Send("closed");
    CefQuitMessageLoop();
  }

  bool Complete() const { return valid_ && closed_; }

 private:
  void Close(bool valid) {
    if (browser_ && !closing_) {
      valid_ = valid;
      closing_ = true;
      browser_->GetHost()->CloseBrowser(true);
    }
  }

  qa::Control& control_;
  CefRefPtr<CefBrowser> browser_;
  std::string fixture_;
  bool blank_ = false;
  bool released_ = false;
  bool loaded_ = false;
  bool painted_ = false;
  bool closing_ = false;
  bool valid_ = false;
  bool closed_ = false;

  IMPLEMENT_REFCOUNTING(Client);
};

}  // namespace

CEF_BOOTSTRAP_EXPORT int RunWinMain(HINSTANCE instance, LPWSTR, int,
                                    void* sandbox_info,
                                    cef_version_info_t* version) {
  if (!sandbox_info || !Compatible(version)) {
    return 80;
  }
  CefMainArgs args(instance);
  const int code = CefExecuteProcess(args, nullptr, sandbox_info);
  if (code >= 0) {
    return code;
  }
  qa::Control control;
  wchar_t cwd[MAX_PATH] = {};
  const DWORD length = GetCurrentDirectoryW(MAX_PATH, cwd);
  auto command = CefCommandLine::CreateCommandLine();
  command->InitFromString(GetCommandLineW());
  if (command->HasSwitches() || command->HasArguments() ||
      length == 0 || length >= MAX_PATH ||
      !std::wcsstr(cwd, L"\\com.taomni.app.qa\\") || !control.Connect() ||
      !control.Send("bootstrap " CEF_VERSION " " CEF_SANDBOX_COMPAT_HASH)) {
    return 81;
  }
  command = nullptr;
  CefSettings settings;
  settings.command_line_args_disabled = true;
  CefString(&settings.root_cache_path) = std::wstring(cwd) + L"\\profile";
  CefString(&settings.log_file) = std::wstring(cwd) + L"\\cef.log";
  CefString(&settings.locale) = "en-US";
  CefRefPtr<Client> client(new Client(control));
  if (!CefInitialize(args, settings, client.get(), sandbox_info)) {
    control.Send("initialize-error " + std::to_string(CefGetExitCode()));
    return 82;
  }
  CefRunMessageLoop();
  const bool complete = client->Complete();
  client = nullptr;
  CefShutdown();
  return control.Send("shutdown") && complete ? 0 : 83;
}
