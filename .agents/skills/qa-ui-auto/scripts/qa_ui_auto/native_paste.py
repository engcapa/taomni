"""Deliver OS editing chords to the focused QA window."""
from __future__ import annotations

import json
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

WIN = r'''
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
 [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr hwnd,uint cmd);
 [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd,out uint processId);
 [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
 [DllImport("user32.dll")] static extern bool AttachThreadInput(uint attach,uint attachTo,bool fAttach);
 [DllImport("user32.dll")] static extern void keybd_event(byte key,byte scan,uint flags,UIntPtr extra);
 delegate bool EnumWindowsProc(IntPtr hwnd,IntPtr lParam);
 [DllImport("user32.dll")] static extern bool EnumWindows(EnumWindowsProc proc,IntPtr lParam);
 static IntPtr FindTargetWindow(Process process) {
  var main=process.MainWindowHandle;
  if(main!=IntPtr.Zero && IsWindowVisible(main)) return main;
  IntPtr found=IntPtr.Zero;
  uint targetPid=(uint)process.Id;
  EnumWindows((h, _) => {
   uint pid=0;
   GetWindowThreadProcessId(h,out pid);
   if(pid!=targetPid || !IsWindowVisible(h)) return true;
   if(GetWindow(h,4)==IntPtr.Zero) { found=h; return false; }
   if(found==IntPtr.Zero) found=h;
   return true;
  }, IntPtr.Zero);
  return found!=IntPtr.Zero ? found : main;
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
  uint actual;
  if(GetForegroundWindow()!=hwnd || IsIconic(hwnd) ||
     GetWindowThreadProcessId(hwnd,out actual)==0 || actual!=(uint)pid) return IntPtr.Zero;
  var gui=new GuiInfo();
  gui.size=(uint)Marshal.SizeOf(typeof(GuiInfo));
  if(!GetGUIThreadInfo(0,ref gui) || gui.active!=hwnd || gui.focus==IntPtr.Zero ||
     GetAncestor(gui.focus,2)!=hwnd) return IntPtr.Zero;
  return gui.focus;
 }
 public static uint Accepted {get; private set;}
 static void Edit(IntPtr hwnd,int pid,byte key) {
  var chord=new Input[]{KeyDown(0x11),KeyDown(key),KeyUp(key),KeyUp(0x11)};
  int size=Marshal.SizeOf(typeof(Input));
  var before=FocusedChild(hwnd,pid);
  // Foreground activation can return before the WebView has keyboard focus.
  // Wait only for stable ownership, with no edit during this interval.
  for(int check=0;check<20;check++) {
   System.Threading.Thread.Sleep(25);
   var current=FocusedChild(hwnd,pid);
   if(current!=IntPtr.Zero && current==before) {
    uint accepted=SendInput(4, chord, size);
    if(accepted!=4) {
     // Never retry the command. Release only presses Windows already took.
     if(accepted>0 && FocusedChild(hwnd,pid)==current) {
      var up=accepted==2 ? new Input[]{KeyUp(key),KeyUp(0x11)} : new Input[]{KeyUp(0x11)};
      SendInput((uint)up.Length,up,size);
     }
     throw new Exception("Windows accepted "+accepted+" of 4 QA keyboard inputs");
    }
    Accepted=accepted;
    return;
   }
   before=current;
  }
  throw new Exception("QA editor window lost keyboard focus");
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
$key=$env:QA_EDIT_KEY.ToUpperInvariant();
$window=[QaPaste]::Run($owners[0].Id,[byte][char]$key);
@{pid=$owners[0].Id;window=$window;transport="Windows OS Ctrl+$key";osInputsAccepted=[QaPaste]::Accepted} | ConvertTo-Json -Compress
'''


def run(ctx, args):
    return _editing_key(ctx, args, "native_paste", "v")


def copy(ctx, args):
    return _editing_key(ctx, args, "native_copy", "c")


def select_all(ctx, args):
    return _editing_key(ctx, args, "native_select_all", "a")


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
                argv = ["osascript", "-l", "JavaScript", "-e", MAC]
            elif system == "Windows":
                argv = ["powershell.exe", "-NoProfile", "-NonInteractive", "-STA", "-Command", WIN]
            else:
                raise StepError(f"{action}: unsupported OS")
            options = {"creationflags": 0x08000000} if system == "Windows" else {}
            result = subprocess.run(argv, env=env, text=True, capture_output=True, timeout=20, **options)
            if result.returncode:
                raise StepError(f"{action}: " + (result.stderr or result.stdout).strip())
            receipt = json.loads(result.stdout)
            if system == "Windows":
                if (not isinstance(receipt, dict)
                        or set(receipt) != {"pid", "window", "transport", "osInputsAccepted"}
                        or receipt["transport"] != f"Windows OS Ctrl+{key.upper()}"
                        or any(type(receipt[k]) is not int or receipt[k] <= 0
                               for k in ("pid", "window", "osInputsAccepted"))
                        or receipt["osInputsAccepted"] != 4):
                    raise StepError(f"{action}: incomplete Windows input receipt")
            observation.update(receipt)
        observation["passed"] = True
        return f"Delivered {observation['transport']} to the focused QA window"
    except Exception as error:
        observation["error"] = str(error)
        raise
    finally:
        with (ctx.case_dir / (action.replace("_", "-") + ".jsonl")).open("a", encoding="utf-8") as stream:
            stream.write(json.dumps(observation) + "\n")
