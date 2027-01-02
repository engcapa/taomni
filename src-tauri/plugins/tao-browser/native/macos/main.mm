#import <Cocoa/Cocoa.h>
#include <cerrno>
#include <libproc.h>
#include <sys/sysctl.h>
#include <unistd.h>

#include "../posix/entry.h"
#include "runtime_check.h"
#ifdef TAO_MAC_DIAGNOSTIC
#include "diagnostic_identity.h"
#endif
#include "include/cef_application_mac.h"
#include "include/wrapper/cef_helpers.h"
#include "include/wrapper/cef_library_loader.h"

namespace {
// A translated process can never attest the native Intel/Apple Silicon run.
bool NativeCpu() {
  int translated = 0;
  size_t size = sizeof(translated);
  if (sysctlbyname("sysctl.proc_translated", &translated, &size, nullptr, 0) == 0)
    return size == sizeof(translated) && !translated;
  return errno == ENOENT;
}

NSRunningApplication* Core() {
  struct proc_bsdinfo parent{};
  auto pid = getppid();
  if (proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &parent, sizeof(parent)) != sizeof(parent) ||
      parent.pbi_uid != getuid() || parent.pbi_ppid <= 1) return nil;
  NSRunningApplication* app = [NSRunningApplication
      runningApplicationWithProcessIdentifier:static_cast<pid_t>(parent.pbi_ppid)];
  if (![app.bundleIdentifier isEqualToString:@"com.taomni.app.qa"] &&
      ![app.bundleIdentifier isEqualToString:@"com.taomni.app"]) return nil;
  return app;
}

void Menu() {
  NSMenu* main = [[NSMenu alloc] initWithTitle:@"Tao Browser"];
  NSMenu* app = [[NSMenu alloc] initWithTitle:@"Tao Browser"];
  NSMenu* file = [[NSMenu alloc] initWithTitle:@"File"];
  NSMenu* edit = [[NSMenu alloc] initWithTitle:@"Edit"];
  for (NSMenu* submenu in @[app, file, edit]) {
    NSMenuItem* item = [main addItemWithTitle:submenu.title action:nullptr keyEquivalent:@""];
    item.submenu = submenu;
  }
  [app addItemWithTitle:@"Quit Taomni…" action:@selector(terminate:) keyEquivalent:@"q"];
  [file addItemWithTitle:@"Close Window" action:@selector(performClose:) keyEquivalent:@"w"];
  [edit addItemWithTitle:@"Undo" action:@selector(undo:) keyEquivalent:@"z"];
  [edit addItemWithTitle:@"Cut" action:@selector(cut:) keyEquivalent:@"x"];
  [edit addItemWithTitle:@"Copy" action:@selector(copy:) keyEquivalent:@"c"];
  [edit addItemWithTitle:@"Paste" action:@selector(paste:) keyEquivalent:@"v"];
  [edit addItemWithTitle:@"Select All" action:@selector(selectAll:) keyEquivalent:@"a"];
  NSApp.mainMenu = main;
#if !__has_feature(objc_arc)
  [app release];
  [file release];
  [edit release];
  [main release];
#endif
}
}  // namespace

@interface TaoBrowserApplication : NSApplication <CefAppProtocol>
@property(nonatomic, assign, getter=isHandlingSendEvent) BOOL handlingSendEvent;
@property(nonatomic, strong) NSRunningApplication* desktop;
@end

@implementation TaoBrowserApplication
- (void)sendEvent:(NSEvent*)event {
  CefScopedSendingEvent scope;
  [super sendEvent:event];
}
- (void)terminate:(id)sender {
  // The desktop owns the unsaved-work and quit decision. Keep the CEF
  // run loop alive through OnBeforeClose, CefShutdown and helper reaping.
  NSRunningApplication* current = Core();
  if (self.desktop && current && ![self.desktop isTerminated] &&
      self.desktop.processIdentifier == current.processIdentifier &&
      self.desktop.launchDate && [self.desktop.launchDate isEqual:current.launchDate]) {
    [self.desktop terminate];
  } else {
    NSBeep();
  }
}
@end

@interface BrowserDelegate : NSObject <NSApplicationDelegate>
@end
@implementation BrowserDelegate
- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication*)sender { return NO; }
@end

int main(int argc, char** argv) {
  if (argc != 1 || getuid() == 0 || !NativeCpu()) return 71;
#ifdef TAO_MAC_DIAGNOSTIC
  if (!tao_browser::macos::diagnostic::BrowserOwner()) return 75;
#endif
  CefScopedLibraryLoader loader;
  if (!loader.LoadInMain() || !tao_browser::macos::LoadedSdkMatches()) return 72;
  @autoreleasepool {
    [TaoBrowserApplication sharedApplication];
    if (![NSApp isKindOfClass:[TaoBrowserApplication class]] ||
        ![NSApp conformsToProtocol:@protocol(CefAppProtocol)]) return 73;
    TaoBrowserApplication* app = (TaoBrowserApplication*)NSApp;
    app.desktop = Core();
#ifdef TAO_MAC_DIAGNOSTIC
#ifdef TAO_MAC_SIGNED_RELEASE
    if (![app.desktop.bundleIdentifier isEqualToString:@"com.taomni.app"]) return 76;
#else
    if (![app.desktop.bundleIdentifier isEqualToString:@"com.taomni.app.qa"]) return 76;
#endif
#endif
    BrowserDelegate* delegate = [[BrowserDelegate alloc] init];
    app.delegate = delegate;
    [app setActivationPolicy:NSApplicationActivationPolicyAccessory];
    Menu();
    int code = tao_browser::posix_host::Run(CefMainArgs(argc, argv), nullptr);
    app.desktop = nil;
    app.delegate = nil;
#if !__has_feature(objc_arc)
    [delegate release];
#endif
    return code;
  }
}
