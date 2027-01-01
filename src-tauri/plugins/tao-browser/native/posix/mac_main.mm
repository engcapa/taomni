#import <Cocoa/Cocoa.h>

#include "include/cef_app.h"
#include "include/cef_application_mac.h"
#include "include/wrapper/cef_helpers.h"
#include "include/wrapper/cef_library_loader.h"

int RunBrowser(CefMainArgs& args);

namespace {
bool quit_requested = false;
}

bool MacQuitRequested() { return quit_requested; }

@interface TaoBrowserDelegate : NSObject <NSApplicationDelegate>
@end

@implementation TaoBrowserDelegate
- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication*)sender {
  return NO;
}
@end

@interface TaoBrowserApplication : NSApplication <CefAppProtocol>
@property(nonatomic, assign, getter=isHandlingSendEvent) BOOL handlingSendEvent;
@end

@implementation TaoBrowserApplication
- (void)terminate:(id)sender {
  // Keep AppKit from directly exiting between OnBeforeClose and CefShutdown.
  // The UI thread polls this together with the private control channel.
  quit_requested = true;
}
- (void)sendEvent:(NSEvent*)event {
  CefScopedSendingEvent scope;
  [super sendEvent:event];
}
@end

int main(int argc, char** argv) {
  if (argc != 1) return 71;
  CefScopedLibraryLoader loader;
  if (!loader.LoadInMain()) return 72;
  @autoreleasepool {
    [TaoBrowserApplication sharedApplication];
    if (![NSApp isKindOfClass:[TaoBrowserApplication class]] ||
        ![NSApp conformsToProtocol:@protocol(CefAppProtocol)]) return 73;
    TaoBrowserDelegate* delegate = [[TaoBrowserDelegate alloc] init];
    NSApp.delegate = delegate;
    [NSApp setActivationPolicy:NSApplicationActivationPolicyProhibited];
    CefMainArgs args(argc, argv);
    const int result = RunBrowser(args);
    NSApp.delegate = nil;
#if !__has_feature(objc_arc)
    [delegate release];
#endif
    return result;
  }
}
