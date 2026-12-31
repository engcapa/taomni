#import <Cocoa/Cocoa.h>

#include <cstdio>
#include "include/cef_app.h"
#include "include/cef_application_mac.h"
#include "include/wrapper/cef_helpers.h"
#include "include/wrapper/cef_library_loader.h"

int RunSurface(CefMainArgs& args);

namespace {
bool quit_requested = false;
}

bool MacQuitRequested() { return quit_requested; }

@interface TaomniQaDelegate : NSObject <NSApplicationDelegate>
@end

@implementation TaomniQaDelegate
- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication*)sender {
  std::fprintf(stderr, "TAO_TRACE lastWindowClosed\n");
  return NO;
}
@end

@interface TaomniQaApplication : NSApplication <CefAppProtocol>
@property(nonatomic, assign, getter=isHandlingSendEvent) BOOL handlingSendEvent;
@end

@implementation TaomniQaApplication
- (void)terminate:(id)sender {
  // Keep AppKit from directly exiting between OnBeforeClose and CefShutdown.
  // The UI thread polls this together with the private control channel.
  std::fprintf(stderr, "TAO_TRACE terminate\n");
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
    [TaomniQaApplication sharedApplication];
    if (![NSApp isKindOfClass:[TaomniQaApplication class]] ||
        ![NSApp conformsToProtocol:@protocol(CefAppProtocol)]) return 73;
    TaomniQaDelegate* delegate = [[TaomniQaDelegate alloc] init];
    NSApp.delegate = delegate;
    [NSApp setActivationPolicy:NSApplicationActivationPolicyProhibited];
    CefMainArgs args(argc, argv);
    const int result = RunSurface(args);
    NSApp.delegate = nil;
#if !__has_feature(objc_arc)
    [delegate release];
#endif
    std::fprintf(stderr, "TAO_TRACE main return=%d\n", result);
    return result;
  }
}
