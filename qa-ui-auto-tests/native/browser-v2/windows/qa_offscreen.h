#pragma once

#include "include/cef_browser.h"
#include "include/cef_render_handler.h"

#include <cstdint>
#include <string>
#include <string_view>

#include "control.h"

namespace qa {

// Only the browser process reads this single-use supervisor selector. No paths,
// URLs, child switches or user data are accepted from the environment.
enum class Surface {
  Window, NetworkCheck, AppContainerCheck, AppContainerOsrCheck, DirectOsrCheck,
  ServiceCheck, IsolatedWindow,
  Offscreen, Workbench, StandardOffscreen, StandardWorkbench,
  D3D11On12Offscreen, D3D11On12Workbench, Engine, Relay, Invalid
};

constexpr bool D3D11On12Surface(Surface surface) {
  return surface == Surface::AppContainerOsrCheck || surface == Surface::D3D11On12Offscreen ||
         surface == Surface::D3D11On12Workbench;
}

constexpr bool WorkbenchSurface(Surface surface) {
  return surface == Surface::Workbench || surface == Surface::StandardWorkbench ||
         surface == Surface::D3D11On12Workbench;
}

constexpr bool OffscreenSurface(Surface surface) {
  return WorkbenchSurface(surface) || D3D11On12Surface(surface) || surface == Surface::DirectOsrCheck ||
         surface == Surface::Offscreen || surface == Surface::StandardOffscreen;
}

constexpr bool StandardSurface(Surface surface) {
  return surface == Surface::ServiceCheck || surface == Surface::AppContainerCheck ||
         D3D11On12Surface(surface) || surface == Surface::DirectOsrCheck ||
         surface == Surface::StandardOffscreen ||
         surface == Surface::StandardWorkbench;
}

constexpr bool IsolatedStartup(Surface surface) {
  return surface == Surface::IsolatedWindow || OffscreenSurface(surface) ||
         surface == Surface::Engine || surface == Surface::Relay;
}

inline Surface ReadSurface() {
  wchar_t value[24] = {};
  SetLastError(ERROR_SUCCESS);
  const auto count = GetEnvironmentVariableW(L"TAOMNI_CEF_QA_SURFACE", value, 24);
  if (!count && GetLastError() == ERROR_ENVVAR_NOT_FOUND) {
    return Surface::Window;
  }
  if (!count || count >= 24 ||
      !SetEnvironmentVariableW(L"TAOMNI_CEF_QA_SURFACE", nullptr)) {
    return Surface::Invalid;
  }
  const std::wstring_view mode(value, count);
  if (mode == L"registered-network") return Surface::NetworkCheck;
  if (mode == L"network-appcontainer") return Surface::AppContainerCheck;
  if (mode == L"network-ac-d3d11") return Surface::DirectOsrCheck;
  if (mode == L"network-ac-osr") return Surface::AppContainerOsrCheck;
  if (mode == L"network-service-only") return Surface::ServiceCheck;
  if (mode == L"install-profile") return Surface::IsolatedWindow;
  if (mode == L"install-osr") return Surface::Offscreen;
  if (mode == L"install-workbench") return Surface::Workbench;
#if defined(TAO_SIGNED_ENGINE)
  if (mode == L"install-ac-engine") return Surface::Engine;
  if (mode == L"install-ac-relay") return Surface::Relay;
#endif
  if (mode == L"install-ac-osr") return Surface::StandardOffscreen;
  if (mode == L"install-ac-workbench") return Surface::StandardWorkbench;
  if (mode == L"install-ac12-osr") return Surface::D3D11On12Offscreen;
  if (mode == L"install-ac12-workbench") return Surface::D3D11On12Workbench;
  return Surface::Invalid;
}

// An input acknowledgement requires both a real click and delivery of a
// character to the focused field. No script is injected by the supervisor.
inline constexpr char kInputPage[] = R"HTML(<!doctype html><html lang="en">
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy"
 content="default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
<title>Waiting for paint</title>
<style>
html{background:#173756;color:white;font:20px 'Segoe UI',sans-serif}
body{margin:48px}input,button{position:absolute;top:160px;width:200px;height:56px;
box-sizing:border-box;padding:12px;border:0;border-radius:6px;font:inherit}
input{left:48px;background:white;color:#143655}button{left:264px;background:#5de1bf;color:#143655}
</style>
<h1>Taomni Browser</h1><p>Offline input check</p>
<input id="text" aria-label="Text input" maxlength="1"><button id="change">Start typing</button>
<script>
const field=document.getElementById('text');
let clicked=false;
document.getElementById('change').onclick=e=>{
  if(e.isTrusted){clicked=true;field.focus()}
};
field.oninput=e=>{
  if(clicked && e.isTrusted && field.value==='y' && document.activeElement===field){
    document.documentElement.style.background='#733753';
    document.title='Taomni QA frame 1';
  }
};
requestAnimationFrame(()=>requestAnimationFrame(()=>document.title='Taomni QA frame 0'));
</script></html>)HTML";

inline constexpr int kWidth = 800;
inline constexpr int kHeight = 500;
inline constexpr DWORD kFrameBytes = kWidth * kHeight * 4;

inline bool StoreFrame(const std::wstring& path, const void* pixels) {
  const HANDLE file = CreateFileW(path.c_str(), GENERIC_WRITE, 0, nullptr,
                                  CREATE_NEW, FILE_ATTRIBUTE_NORMAL, nullptr);
  if (file == INVALID_HANDLE_VALUE) return false;
  DWORD written = 0;
  const bool success = WriteFile(file, pixels, kFrameBytes, &written, nullptr) &&
                       written == kFrameBytes;
  return CloseHandle(file) && success;
}

class Offscreen final : public CefRenderHandler {
 public:
  Offscreen(Control& control, const std::wstring& root)
      : control_(control), root_(root) {}

  void GetViewRect(CefRefPtr<CefBrowser>, CefRect& rect) override {
    rect = CefRect(0, 0, kWidth, kHeight);
  }

  bool GetScreenInfo(CefRefPtr<CefBrowser>, CefScreenInfo& screen) override {
    // This fixed pixel control must not inherit the monitor's DPI setting.
    screen.device_scale_factor = 1.0f;
    screen.rect = CefRect(0, 0, kWidth, kHeight);
    screen.available_rect = screen.rect;
    return true;
  }

  void OnPaint(CefRefPtr<CefBrowser>, PaintElementType type, const RectList&,
               const void* buffer, int width, int height) override {
    if (type != PET_VIEW || !buffer || width != kWidth || height != kHeight ||
        stage_ == Stage::Complete || stage_ == Stage::Failed) {
      return;
    }
    const auto* pixels = static_cast<const uint32_t*>(buffer);
    const auto color = stage_ == Stage::Blank ? 0xffffffffu :
                       stage_ == Stage::Page ? 0xff173756u : 0xff733753u;
    if (pixels[0] != color || pixels[kWidth * kHeight - 1] != color) return;
    if (stage_ == Stage::Blank && !blank_painted_) {
      blank_painted_ = StoreFrame(root_ + L"\\blank.bgra", buffer) &&
                       control_.Send("frame blank");
      if (!blank_painted_) Fail();
    } else if (stage_ == Stage::Page && !page_painted_) {
      page_painted_ = StoreFrame(root_ + L"\\page.bgra", buffer) &&
                      control_.Send("frame page");
      if (!page_painted_) Fail();
    } else if (stage_ == Stage::Input) {
      if (StoreFrame(root_ + L"\\input.bgra", buffer) && control_.Send("frame input")) {
        stage_ = Stage::Complete;
      } else {
        Fail();
      }
    }
  }

  bool BlankPainted() const { return blank_painted_ && stage_ == Stage::Blank; }

  bool BeginDocument() {
    if (stage_ != Stage::Blank || !blank_painted_) return false;
    stage_ = Stage::Page;
    return true;
  }

  bool Input(CefRefPtr<CefBrowserHost> host) {
    if (stage_ != Stage::Page || !page_painted_ || !host) return false;
    stage_ = Stage::Input;
    host->SetFocus(true);
    CefMouseEvent mouse;
    mouse.x = 350;
    mouse.y = 184;
    host->SendMouseMoveEvent(mouse, false);
    mouse.modifiers = EVENTFLAG_LEFT_MOUSE_BUTTON;
    host->SendMouseClickEvent(mouse, MBT_LEFT, false, 1);
    mouse.modifiers = 0;
    host->SendMouseClickEvent(mouse, MBT_LEFT, true, 1);
    CefKeyEvent key;
    key.type = KEYEVENT_RAWKEYDOWN;
    key.windows_key_code = 'Y';
    key.native_key_code = 1 | (0x15 << 16);
    host->SendKeyEvent(key);
    key.type = KEYEVENT_CHAR;
    key.windows_key_code = 'y';
    key.character = key.unmodified_character = 'y';
    host->SendKeyEvent(key);
    key.type = KEYEVENT_KEYUP;
    key.windows_key_code = 'Y';
    key.native_key_code = static_cast<int>(0xc0150001u);
    key.character = key.unmodified_character = 0;
    host->SendKeyEvent(key);
    return true;
  }

  bool InputSent() const { return stage_ == Stage::Input || Complete(); }
  bool Complete() const { return stage_ == Stage::Complete; }

 private:
  enum class Stage { Blank, Page, Input, Complete, Failed };
  void Fail() {
    stage_ = Stage::Failed;
    control_.Send("frame-error");
  }
  Control& control_;
  const std::wstring root_;
  Stage stage_ = Stage::Blank;
  bool blank_painted_ = false;
  bool page_painted_ = false;

  IMPLEMENT_REFCOUNTING(Offscreen);
};

}  // namespace qa
