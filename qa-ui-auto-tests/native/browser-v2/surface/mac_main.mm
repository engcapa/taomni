#import <Cocoa/Cocoa.h>

#include "include/cef_app.h"
#include "include/cef_application_mac.h"
#include "include/wrapper/cef_helpers.h"
#include "include/wrapper/cef_library_loader.h"

int RunSurface(CefMainArgs& args);

@interface TaomniQaApplication : NSApplication <CefAppProtocol>
@property(nonatomic, assign, getter=isHandlingSendEvent) BOOL handlingSendEvent;
@end

@implementation TaomniQaApplication
- (void)sendEvent:(NSEvent*)event {
  CefScopedSendingEvent scope;
  [super sendEvent:event];
}
@end

int main(int argc, char** argv) {
  @autoreleasepool {
    if (argc != 1) return 71;
    CefScopedLibraryLoader loader;
    if (!loader.LoadInMain()) return 72;
    [TaomniQaApplication sharedApplication];
    if (![NSApp conformsToProtocol:@protocol(CefAppProtocol)]) return 73;
    [NSApp setActivationPolicy:NSApplicationActivationPolicyProhibited];
    CefMainArgs args(argc, argv);
    return RunSurface(args);
  }
}
