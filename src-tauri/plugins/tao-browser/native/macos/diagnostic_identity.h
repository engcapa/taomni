#pragma once

#ifndef TAO_MAC_DIAGNOSTIC
#error Only the independent macOS diagnostic targets may use this admission path
#endif

#include <Security/Security.h>
#include <libproc.h>
#include <string>
#include <sys/stat.h>
#include <unistd.h>

namespace tao_browser::macos {
namespace diagnostic {
#ifdef TAO_MAC_SIGNED_RELEASE
inline const auto kHost = CFSTR("com.taomni.module.tao-browser");
inline const auto kBrowser = CFSTR("com.taomni.browser.diagnostic");
constexpr char kContainer[] = "/com.taomni.app/plugins/tao-browser/";
#else
inline const auto kHost = CFSTR("com.taomni.app.qa.browserhost");
inline const auto kBrowser = CFSTR("com.taomni.app.qa.browserengine.diagnostic");
constexpr char kContainer[] = "/com.taomni.app.qa/plugins/tao-browser/";
#endif

// A running process is the authority. Never accept an identifier or a
// certificate read from a plist, command line or another file on disk.
inline CFDictionaryRef SigningInfo(pid_t pid) {
  SecCodeRef code = nullptr;
  if (pid == getpid()) {
    if (SecCodeCopySelf(kSecCSDefaultFlags, &code) != errSecSuccess) return nullptr;
  } else {
    CFNumberRef number = CFNumberCreate(nullptr, kCFNumberIntType, &pid);
    if (!number) return nullptr;
    const void* keys[] = {kSecGuestAttributePid};
    const void* values[] = {number};
    auto attributes = CFDictionaryCreate(nullptr, keys, values, 1, &kCFTypeDictionaryKeyCallBacks,
                                         &kCFTypeDictionaryValueCallBacks);
    CFRelease(number);
    if (!attributes) return nullptr;
    auto status = SecCodeCopyGuestWithAttributes(nullptr, attributes, kSecCSDefaultFlags, &code);
    CFRelease(attributes);
    if (status != errSecSuccess) return nullptr;
  }
  CFDictionaryRef information = nullptr;
  SecStaticCodeRef image = nullptr;
  if (SecCodeCheckValidity(code, kSecCSDefaultFlags, nullptr) == errSecSuccess &&
      SecCodeCopyStaticCode(code, kSecCSDefaultFlags, &image) == errSecSuccess) {
    if (SecCodeCopySigningInformation(image, kSecCSSigningInformation, &information) != errSecSuccess)
      information = nullptr;
    CFRelease(image);
  }
  CFRelease(code);
  return information;
}

inline bool ParentIdentity(pid_t parent, CFStringRef expected) {
  auto host = SigningInfo(parent);
  if (!host) return false;
  auto identifier = CFDictionaryGetValue(host, kSecCodeInfoIdentifier);
  bool valid = identifier && CFEqual(identifier, expected);
#ifdef TAO_MAC_SIGNED_RELEASE
  auto current = SigningInfo(getpid());
  auto leaf = [](CFDictionaryRef info) -> const void* {
    if (!info) return nullptr;
    auto certificates = static_cast<CFArrayRef>(CFDictionaryGetValue(info, kSecCodeInfoCertificates));
    if (!certificates || CFGetTypeID(certificates) != CFArrayGetTypeID() ||
        CFArrayGetCount(certificates) == 0) return nullptr;
    return CFArrayGetValueAtIndex(certificates, 0);
  };
  auto our_leaf = leaf(current);
  auto parent_leaf = leaf(host);
  valid = valid && our_leaf && parent_leaf && CFEqual(our_leaf, parent_leaf);
  if (current) CFRelease(current);
#endif
  CFRelease(host);
  return valid && parent > 1 && getppid() == parent;
}

inline std::string Image(pid_t pid) {
  char path[PROC_PIDPATHINFO_MAXSIZE]{};
  if (pid <= 1 || proc_pidpath(pid, path, sizeof(path)) <= 0) return {};
  return path;
}

inline bool BrowserOwner() {
  pid_t host = getppid();
  if (getpgrp() != getpid() || host <= 1) return false;
  auto app = Image(getpid()), owner = Image(host);
  auto base = app.find(std::string(kContainer) + "data/volatile/");
  if (base == std::string::npos ||
      !app.ends_with("/diagnostic/taomni_browser.app/Contents/MacOS/taomni_browser") ||
      !owner.starts_with(app.substr(0, base) + kContainer + "versions/") ||
      !owner.ends_with("/taomni-plugin-tao-browser")) return false;
  return ParentIdentity(host, kHost);
}

inline bool HelperOwner() {
  auto parent = getppid();
  if (parent <= 1 || getpgrp() != parent) return false;
  auto image = Image(getpid());
  constexpr char path[] = "/diagnostic/taomni_browser.app/Contents/";
  auto pos = image.rfind(path);
  if (pos == std::string::npos || image.find(std::string(kContainer) + "data/volatile/") == image.npos)
    return false;
  const auto root = image.substr(0, pos) + path;
  return image.starts_with(root + "Frameworks/taomni_browser Helper") &&
         Image(parent) == root + "MacOS/taomni_browser" && ParentIdentity(parent, kBrowser);
}

// Match the execution descriptor inherited from the owner against this
// launch's directory. No persistent profile or sibling tree is eligible.
inline bool TemporaryRoot(const std::string& root) {
  auto image = Image(getpid());
  auto pos = image.rfind("/.cef-runtime-");
  if (pos == image.npos || root != image.substr(0, pos) + "/cef") return false;
  struct stat lock{}, disk{}, dir{};
  return fstat(203, &lock) == 0 && S_ISREG(lock.st_mode) && lock.st_nlink == 1 &&
         lock.st_uid == getuid() && !(lock.st_mode & 077) &&
         lstat((image.substr(0, pos) + "/.cef-execution").c_str(), &disk) == 0 &&
         disk.st_dev == lock.st_dev && disk.st_ino == lock.st_ino &&
         lstat(root.c_str(), &dir) == 0 && S_ISDIR(dir.st_mode) &&
         dir.st_uid == getuid() && !(dir.st_mode & 077);
}
}  // namespace diagnostic
}  // namespace tao_browser::macos
