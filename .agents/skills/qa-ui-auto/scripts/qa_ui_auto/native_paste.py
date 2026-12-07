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
   keybd_event(0x11,0,0,UIntPtr.Zero);
   try { keybd_event(key,0,0,UIntPtr.Zero); keybd_event(key,0,2,UIntPtr.Zero); }
   finally { keybd_event(0x11,0,2,UIntPtr.Zero); }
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
@{pid=$owners[0].Id;window=$window;transport="Windows OS Ctrl+$key"} | ConvertTo-Json -Compress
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
            result = subprocess.run(argv, env=env, text=True, capture_output=True, timeout=20)
            if result.returncode:
                raise StepError(f"{action}: " + (result.stderr or result.stdout).strip())
            observation.update(json.loads(result.stdout))
        observation["passed"] = True
        return f"Delivered {observation['transport']} to the focused QA window"
    except Exception as error:
        observation["error"] = str(error)
        raise
    finally:
        with (ctx.case_dir / (action.replace("_", "-") + ".jsonl")).open("a", encoding="utf-8") as stream:
            stream.write(json.dumps(observation) + "\n")
