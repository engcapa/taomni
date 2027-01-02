"""Deliver OS editing chords to the focused QA window."""
from __future__ import annotations

from contextlib import contextmanager, nullcontext, suppress
import json
import re
from pathlib import Path
import platform
import subprocess

from .steps import StepError

MAC = r'''
ObjC.import('AppKit');
const env = $.NSProcessInfo.processInfo.environment;
const exe = ObjC.unwrap(env.objectForKey('QA_PASTE_APPLICATION'));
const key = ObjC.unwrap(env.objectForKey('QA_EDIT_KEY'));
const apps = $.NSWorkspace.sharedWorkspace.runningApplications;
const pids = [];
for (let i=0;i<apps.count;i++) { const app=apps.objectAtIndex(i); try { if (ObjC.unwrap(app.executableURL.path) === exe) pids.push(Number(app.processIdentifier)); } catch (_) {} }
if (pids.length !== 1) throw new Error('No unique QA executable process');
const events=Application('System Events');
const app=events.processes.whose({unixId:pids[0]})[0];
app.frontmost=true;
if (!app.frontmost()) throw new Error('QA application did not become frontmost');
events.keystroke(key,{using:['command down']});
JSON.stringify({pid:pids[0],transport:'macOS OS Cmd+'+key.toUpperCase()});
'''

WIN_OWNER = r'''
$ErrorActionPreference='Stop';
Add-Type @"
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
public static class QaPaste {
 [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr hwnd);
 [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")] static extern bool BringWindowToTop(IntPtr hwnd);
 [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr hwnd,int cmd);
 [DllImport("user32.dll")] static extern bool IsIconic(IntPtr hwnd);
 [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
 [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd,out uint processId);
 [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
 [DllImport("user32.dll")] static extern bool AttachThreadInput(uint attach,uint attachTo,bool fAttach);
 [DllImport("user32.dll")] static extern void keybd_event(byte key,byte scan,uint flags,UIntPtr extra);
 delegate bool EnumWindowsProc(IntPtr hwnd,IntPtr lParam);
 [DllImport("user32.dll")] static extern bool EnumWindows(EnumWindowsProc proc,IntPtr lParam);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr hwnd,System.Text.StringBuilder title,int count);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd,System.Text.StringBuilder name,int count);
 [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr hwnd,EnumWindowsProc proc,IntPtr state);
 [DllImport("user32.dll")] static extern IntPtr SetFocus(IntPtr hwnd);
 static string WindowClass(IntPtr hwnd) {
  var name=new System.Text.StringBuilder(128);
  GetClassName(hwnd,name,name.Capacity);
  return name.ToString();
 }
 static bool Owned(IntPtr hwnd,int pid) {
  uint actual;
  return hwnd!=IntPtr.Zero && GetWindowThreadProcessId(hwnd,out actual)!=0 && actual==(uint)pid && IsWindowVisible(hwnd);
 }
 static IntPtr FindTargetWindow(Process process) {
  string title=Environment.GetEnvironmentVariable("QA_EDIT_TITLE");
  if(String.IsNullOrWhiteSpace(title) || title.Length>1024) throw new Exception("Missing editor window identity");
  IntPtr found=IntPtr.Zero;
  int count=0;
  EnumWindows((h, _) => {
   if(!Owned(h,process.Id) || WindowClass(h)!="Tauri Window") return true;
   var text=new System.Text.StringBuilder(1026);
   if(GetWindowText(h,text,text.Capacity)==title.Length && text.ToString()==title) {
    found=h;
    count++;
   }
   return true;
  },IntPtr.Zero);
  if(count!=1) throw new Exception("Expected a unique visible QA editor window, got "+count);
  return found;
 }
 static bool IsEditorView(IntPtr hwnd,int pid,IntPtr child) {
  if(child==IntPtr.Zero || child==hwnd || GetAncestor(child,2)!=hwnd ||
     !IsWindowVisible(child) || WindowClass(child)!="Chrome_WidgetWin_1") return false;
  // Accept only the trusted shell's WebView2. Site children in their own
  // browser host do not own the editor, even under the same top-level HWND.
  for(var parent=GetAncestor(child,1);parent!=IntPtr.Zero && parent!=hwnd;parent=GetAncestor(parent,1)) {
   if(WindowClass(parent)=="TaomniBrowserHost") return false;
   if(WindowClass(parent)=="WRY_WEBVIEW" && GetAncestor(parent,1)==hwnd && Owned(parent,pid)) return true;
  }
  return false;
 }
 static IntPtr EditorView(IntPtr hwnd,int pid) {
  int count=0;
  IntPtr target=IntPtr.Zero;
  EnumChildWindows(hwnd,(h, _) => {
   if(IsEditorView(hwnd,pid,h)) {
    target=h;
    count++;
   }
   return true;
  },IntPtr.Zero);
  if(count!=1) throw new Exception("Expected one visible QA WebView2 child, got "+count);
  return target;
 }
 static bool EnsureForeground(IntPtr hwnd) {
  if(IsIconic(hwnd)) ShowWindow(hwnd,9);
  uint ignored;
  uint targetThread=GetWindowThreadProcessId(hwnd,out ignored);
  uint currentThread=GetCurrentThreadId();
  for(int attempt=0; attempt<5; attempt++) {
   var fg=GetForegroundWindow();
   if(fg==hwnd) return true;
   SetForegroundWindow(hwnd);
   BringWindowToTop(hwnd);
   if(GetForegroundWindow()==hwnd) return true;
   uint fgThread=fg!=IntPtr.Zero ? GetWindowThreadProcessId(fg,out ignored) : 0;
   bool attachedFg=fgThread!=0 && fgThread!=currentThread && AttachThreadInput(currentThread,fgThread,true);
   bool attachedTarget=targetThread!=0 && targetThread!=currentThread && targetThread!=fgThread && AttachThreadInput(currentThread,targetThread,true);
   try {
    if(attempt>=1) {
     keybd_event(0x12,0,0,UIntPtr.Zero);
     keybd_event(0x12,0,2,UIntPtr.Zero);
    }
    SetForegroundWindow(hwnd);
    BringWindowToTop(hwnd);
   } finally {
    if(attachedTarget) AttachThreadInput(currentThread,targetThread,false);
    if(attachedFg) AttachThreadInput(currentThread,fgThread,false);
   }
   System.Threading.Thread.Sleep(50);
   if(GetForegroundWindow()==hwnd) return true;
  }
  return false;
 }
 // KEYBDINPUT and MOUSEINPUT share the Win32 INPUT union. Retain native
 // pointer alignment so cbSize is correct for a 32- or 64-bit helper.
 [StructLayout(LayoutKind.Sequential)]
 struct Mouse { public int x,y; public uint data,flags,time; public UIntPtr extra; }
 [StructLayout(LayoutKind.Sequential)]
 struct Keyboard { public ushort vk,scan; public uint flags,time; public UIntPtr extra; }
 [StructLayout(LayoutKind.Explicit)]
 struct Payload {
  [FieldOffset(0)] public Mouse mouse;
  [FieldOffset(0)] public Keyboard keyboard;
 }
 [StructLayout(LayoutKind.Sequential)]
 struct Input { public uint type; public Payload data; }
 [StructLayout(LayoutKind.Sequential)]
 struct GuiInfo {
  public uint size,flags;
  public IntPtr active,focus,capture,menu,move,caret;
  public int left,top,right,bottom;
 }
 [DllImport("user32.dll")] static extern bool GetGUIThreadInfo(uint thread,ref GuiInfo info);
 [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr hwnd,uint flags);
 [DllImport("user32.dll")] static extern uint MapVirtualKey(uint code,uint map);
 [DllImport("user32.dll",SetLastError=true)] static extern uint SendInput(uint count, Input[] data, int size);
 static Input KeyDown(byte vk) {
  var press=new Input();
  press.type=1;
  press.data.keyboard.vk=vk;
  press.data.keyboard.scan=(ushort)MapVirtualKey(vk,0);
  return press;
 }
 static Input KeyUp(byte vk) {
  var release=KeyDown(vk);
  release.data.keyboard.flags=2;
  return release;
 }
 static IntPtr FocusedChild(IntPtr hwnd,int pid) {
  if(GetForegroundWindow()!=hwnd || IsIconic(hwnd) || !Owned(hwnd,pid)) return IntPtr.Zero;
  var gui=new GuiInfo();
  gui.size=(uint)Marshal.SizeOf(typeof(GuiInfo));
  if(!GetGUIThreadInfo(0,ref gui) || gui.active!=hwnd || gui.focus==hwnd ||
     !IsEditorView(hwnd,pid,gui.focus)) return IntPtr.Zero;
  return gui.focus;
 }
 static void RestoreEditorFocus(IntPtr hwnd,int pid,IntPtr child) {
  // An inactive Tauri shell can be activated with keyboard focus on the
  // frame itself. Repair only that state. Never steal another child's focus.
  uint ignored;
  uint target=GetWindowThreadProcessId(child,out ignored);
  uint current=GetCurrentThreadId();
  bool attached=target!=0 && target!=current && AttachThreadInput(current,target,true);
  if(!attached && current!=target) return;
  try {
   var gui=new GuiInfo();
   gui.size=(uint)Marshal.SizeOf(typeof(GuiInfo));
   if(GetForegroundWindow()==hwnd && Owned(hwnd,pid) && IsEditorView(hwnd,pid,child) &&
      GetGUIThreadInfo(0,ref gui) && gui.active==hwnd && gui.focus==hwnd) SetFocus(child);
  } finally {
   if(attached) AttachThreadInput(current,target,false);
  }
 }
 public static long FocusWindow {get; private set;}
 public static uint Accepted {get; private set;}
 static void Edit(IntPtr hwnd,int pid,byte key) {
  var chord=new Input[]{KeyDown(0x11),KeyDown(key),KeyUp(key),KeyUp(0x11)};
  int size=Marshal.SizeOf(typeof(Input));
  var child=EditorView(hwnd,pid);
  var before=FocusedChild(hwnd,pid);
  // Foreground activation can return before the WebView has keyboard focus.
  // Wait only for stable ownership, with no edit during this interval.
  for(int check=0;check<20;check++) {
   System.Threading.Thread.Sleep(25);
   var current=FocusedChild(hwnd,pid);
   if(check==2 && current==IntPtr.Zero) RestoreEditorFocus(hwnd,pid,child);
   if(current==child && current==before) {
    uint accepted=SendInput(4, chord, size);
    if(accepted!=4) {
     // Never retry the command. Release only presses Windows already took.
     if(accepted>0 && FocusedChild(hwnd,pid)==current) {
      var up=accepted==2 ? new Input[]{KeyUp(key),KeyUp(0x11)} : new Input[]{KeyUp(0x11)};
      SendInput((uint)up.Length,up,size);
     }
     throw new Exception("Windows accepted "+accepted+" of 4 QA keyboard inputs");
    }
    FocusWindow=child.ToInt64();
    Accepted=accepted;
    return;
   }
   before=current;
  }
  throw new Exception("QA editor window lost keyboard focus");
 }
 // Activate before opening a sensitive prompt. Never send an edit chord.
 public static string FocusOnly(int pid) {
  using(var process=Process.GetProcessById(pid)) {
   var hwnd=FindTargetWindow(process);
   if(!EnsureForeground(hwnd)) return "background";
   var child=EditorView(hwnd,pid);
   var before=FocusedChild(hwnd,pid);
   for(int check=0;check<20;check++) {
    System.Threading.Thread.Sleep(25);
    var current=FocusedChild(hwnd,pid);
    if(check==2 && current==IntPtr.Zero) RestoreEditorFocus(hwnd,pid,child);
    if(current==child && current==before) return "focused";
    before=current;
   }
   return "inactive-child";
  }
 }
 public static long Run(int pid, byte key) {
  using(var process=Process.GetProcessById(pid)) {
   var hwnd=FindTargetWindow(process);
   if(hwnd==IntPtr.Zero) throw new Exception("QA window handle missing");
   if(!EnsureForeground(hwnd)) {
    var fg=GetForegroundWindow();
    uint fgPid=0;
    if(fg!=IntPtr.Zero) GetWindowThreadProcessId(fg,out fgPid);
    throw new Exception("QA window not foreground (target=" + hwnd.ToInt64() + ", fg=" + fg.ToInt64() + ", fgPid=" + fgPid + ")");
   }
   Edit(hwnd,pid,key);
   return hwnd.ToInt64();
  }
 }
}
"@;
$application=[IO.Path]::GetFullPath($env:QA_PASTE_APPLICATION);
$owners=@(Get-Process | Where-Object { try { $_.Path -eq $application } catch { $false } });
if($owners.Count -ne 1){throw 'No unique QA executable process'};
'''

WIN = WIN_OWNER + r'''
$key=$env:QA_EDIT_KEY.ToUpperInvariant();
$window=[QaPaste]::Run($owners[0].Id,[byte][char]$key);
@{pid=$owners[0].Id;window=$window;focusedChild=[QaPaste]::FocusWindow;transport="Windows OS Ctrl+$key";osInputsAccepted=[QaPaste]::Accepted} | ConvertTo-Json -Compress
'''


def run(ctx, args):
    return _editing_key(ctx, args, "native_paste", "v")


def copy(ctx, args):
    return _editing_key(ctx, args, "native_copy", "c")


def select_all(ctx, args):
    return _editing_key(ctx, args, "native_select_all", "a")


def _active_craft_frame(session, selector):
    # Return the active element's W3C reference. A selector lookup could
    # choose another tab's editor when multiple documents are open.
    target = session.execute("""
        const frame = document.activeElement;
        if (window !== window.top || !(frame instanceof HTMLIFrameElement) ||
            !frame.matches(%s) || !frame.getClientRects().length ||
            frame.getAttribute("sandbox") !== "allow-scripts" ||
            new URL(frame.src).origin !== location.origin) return null;
        return {frame, src: frame.src};
    """ % json.dumps(selector))
    element = "element-6066-11e4-a52e-4f735466cecf"
    if (not isinstance(target, dict) or not isinstance(target.get("frame"), dict)
            or not isinstance(target["frame"].get(element), str) or not target["frame"][element]
            or not isinstance(target.get("src"), str)):
        raise StepError("Windows editor requires the focused sandboxed Craft frame")
    src = target["src"]
    asset = re.fullmatch(
        r"https?://tauri\.localhost/__taomni_plugins__/taoffice-(word|excel|ppt|pdf)/"
        r"[0-9]+\.[0-9]+\.[0-9]+(?:[-+][A-Za-z0-9.+-]+)?/frontend/craft-editor\.sandbox\.html(#workspace)?", src)
    if not asset or (asset[2] and asset[1] != "pdf"):
        raise StepError("Windows editor requires the installed Craft document")
    return {element: target["frame"][element]}, src


@contextmanager
def _windows_key_observer(session, selector, key, observation):
    from .craft_menu_input import SELECTOR as craft_selector

    # Keyboard events never propagate from a child document to its parent.
    # Enter only the installed Craft frame. Keep its opaque origin intact.
    src = None
    if selector == craft_selector:
        frame, src = _active_craft_frame(session, selector)
        session.request("POST", session.endpoint("/frame"), {"id": frame})
        observation["editorContext"] = "craft-frame"
    try:
        token = _watch_windows_key(session, selector, key, src)
        try:
            yield token
        finally:
            with suppress(Exception):
                session.execute(f"window[{token}]?.dispose()")
    finally:
        if src is not None:
            session.request("POST", session.endpoint("/frame"), {"id": None})


def _watch_windows_key(session, selector, key, src=None):
    """Observe one trusted chord at the original editor without capturing its contents."""
    from uuid import uuid4
    token = json.dumps("__qaEditorKey" + uuid4().hex)
    script = """
        const element = document.activeElement;
        const frameUrl = %s;
        if (frameUrl && (window === window.top || window.origin !== "null" ||
            location.href !== frameUrl || !document.hasFocus() ||
            element instanceof HTMLIFrameElement)) return false;
        const field = frameUrl ? document.documentElement : [...document.querySelectorAll(%s)].find(node =>
          node.getClientRects().length && (node === element || node.contains(element)));
        if (!element || !field) return false;
        const token = %s;
        let received = false;
        const keydown = event => {
          if (event.isTrusted && event.ctrlKey && !event.repeat && !event.altKey &&
              !event.shiftKey && !event.metaKey && event.code === %s &&
              event.target === element && element.isConnected && field.contains(element) &&
              (!frameUrl || (document.hasFocus() && location.href === frameUrl))) {
            received = true;
          }
        };
        window.addEventListener("keydown", keydown, true);
        const timeout = window.setTimeout(dispose, 25000);
        function dispose() {
          window.clearTimeout(timeout);
          window.removeEventListener("keydown", keydown, true);
          delete window[token];
        }
        window[token] = {received: () => received, dispose};
        return true;
    """ % (json.dumps(src), json.dumps(selector), token, json.dumps("Key" + key.upper()))
    if session.execute(script) is not True:
        raise StepError("Windows editor lost its original focus before input")
    return token


def _trusted_editor_key(session, token):
    from .deadline import budget_time as time
    deadline = time.monotonic() + 1.5
    while True:
        value = session.execute(f"return window[{token}]?.received()")
        if value is True:
            return True
        if value is not False or time.monotonic() >= deadline:
            return False
        time.sleep(.04)


def _editing_key(ctx, args, action, key):
    if not isinstance(args, dict) or set(args) != {"selector"} or not isinstance(args["selector"], str) or not args["selector"]:
        raise StepError(f"{action}: expected one focused editor selector")
    if getattr(ctx, "dry_run", False):
        return f"dry-run; no OS chord for {action}"
    selector = args["selector"]
    focused = ctx.session.execute(
        "return [...document.querySelectorAll(" + json.dumps(selector) + ")]"
        ".some(el => el.getClientRects().length > 0 && (el === document.activeElement || el.contains(document.activeElement)));"
    )
    if focused is not True:
        raise StepError(f"{action}: target does not own focus")
    observation = {"selector": selector, "syntheticClipboardEvent": False, "passed": False}
    try:
        system = platform.system()
        if system == "Linux":
            from . import wayland
            if wayland.active():
                window = wayland.command("activate", application=str(Path(ctx.session.application).resolve()))
                wayland.command("keys", chords=[[0xffe3, ord(key)]])
                observation.update(transport=f"Mutter OS Ctrl+{key.upper()}", window=window)
            else:
                from .native_steps import _activate_x11_application, _inject_x11_keys
                window, identity = _activate_x11_application(Path(ctx.session.application))
                _inject_x11_keys([f"Control+{key}"])
                observation.update(transport=f"X11 OS Ctrl+{key.upper()}", window=window, identity=identity)
        else:
            import os
            env = {**os.environ, "QA_PASTE_APPLICATION": str(Path(ctx.session.application).resolve()),
                   "QA_EDIT_KEY": key}
            if system == "Darwin":
                observer = nullcontext()
                argv = ["osascript", "-l", "JavaScript", "-e", MAC]
            elif system == "Windows":
                from native_pointer_buttons import _native_window
                env["QA_EDIT_TITLE"] = _native_window(ctx.session)["title"]
                observer = _windows_key_observer(ctx.session, selector, key, observation)
                argv = ["powershell.exe", "-NoProfile", "-NonInteractive", "-STA", "-Command", WIN]
            else:
                raise StepError(f"{action}: unsupported OS")
            options = {"creationflags": 0x08000000} if system == "Windows" else {}
            with observer as watched:
                result = subprocess.run(argv, env=env, text=True, capture_output=True, timeout=20, **options)
                if result.returncode:
                    raise StepError(f"{action}: " + (result.stderr or result.stdout).strip())
                receipt = json.loads(result.stdout)
                if system == "Windows":
                    if (not isinstance(receipt, dict)
                            or set(receipt) != {"pid", "window", "focusedChild", "transport", "osInputsAccepted"}
                            or receipt["transport"] != f"Windows OS Ctrl+{key.upper()}"
                            or any(type(receipt[k]) is not int or receipt[k] <= 0
                                   for k in ("pid", "window", "focusedChild", "osInputsAccepted"))
                            or receipt["focusedChild"] == receipt["window"]
                            or receipt["osInputsAccepted"] != 4):
                        raise StepError(f"{action}: incomplete Windows input receipt")
                observation.update(receipt)
                if watched is not None:
                    observation["trustedKeydown"] = _trusted_editor_key(ctx.session, watched)
                    if not observation["trustedKeydown"]:
                        raise StepError(f"{action}: no trusted Ctrl+{key.upper()} reached the original editor")
        observation["passed"] = True
        return f"Delivered {observation['transport']} to the focused QA window"
    except Exception as error:
        observation["error"] = str(error)
        raise
    finally:
        with (ctx.case_dir / (action.replace("_", "-") + ".jsonl")).open("a", encoding="utf-8") as stream:
            stream.write(json.dumps(observation) + "\n")
