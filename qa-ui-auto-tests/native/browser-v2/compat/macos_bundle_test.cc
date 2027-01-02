#include "macos/bundle_path.h"

#include "macos/compositor.h"
#ifdef __APPLE__
#include <libproc.h>
#else
#define PROC_PIDPATHINFO_MAXSIZE 4096
#endif
#include "macos/browser_image.h"
#include <fcntl.h>

#include <cassert>
#include <map>
#include <string>

namespace {
struct Flags {
  std::map<std::string, std::string> switches;
  void AppendSwitchWithValue(const char* key, const char* value) {
    assert(switches.emplace(key, value).second);
  }
  void AppendSwitch(const char* key) { AppendSwitchWithValue(key, ""); }
};

void CheckImage() {
  using tao_browser::macos::PinSingleUseBundle;
  std::string list;
  assert(PinSingleUseBundle("", list) && list == "MacAppCodeSignClone");
  list = "SpareRendererForSitePerProcess,NativeNotifications";
  assert(PinSingleUseBundle("NetworkServiceSandbox,MacAppCodeSignCloneRenameAsBundle", list));
  assert(PinSingleUseBundle("", list));
  assert(list == "SpareRendererForSitePerProcess,NativeNotifications,MacAppCodeSignClone");
  for (auto bad : {"MacAppCodeSignClone", "Other,MacAppCodeSignClone<Trial",
                   "MacAppCodeSignClone:param/value", "*MacAppCodeSignClone"}) {
    assert(!PinSingleUseBundle(bad, list));
  }
  for (std::string bad : {"MacAppCodeSignClone,MacAppCodeSignClone",
                         "MacAppCodeSignClone<Trial", "MacAppCodeSignClone "}) {
    assert(!PinSingleUseBundle("", bad));
  }
  const char* app = "/lease/taomni_browser.app";
  assert(tao_browser_image(app, "/lease/taomni_browser.app/Contents/MacOS/taomni_browser") == 1);
  assert(tao_browser_image(app, "/lease/taomni_browser.app/Contents/MacOS/other") == -44);
  assert(tao_browser_image(app, "/lease/taomni_browser.app/Contents/MacOS/Taomni_browser") == -41);
  assert(tao_browser_image(app, "/private/X/code_sign_clone.test/taomni_browser.app.bundle/Contents/MacOS/taomni_browser") == -43);
  assert(tao_browser_image(app, "/System/Volumes/Data/lease/taomni_browser.app/Contents/MacOS/taomni_browser") == -42);
  assert(tao_browser_image(app, "/private/X/test.code_sign_clone/code_sign_clone.sample/"
                                "taomni_browser.app.bundle/Contents/MacOS/taomni_browser") == -47);
  assert(tao_browser_image(app, "/other") == -21);
  assert(tao_browser_image(std::string(4096, '/').c_str(), "/other") == -40);
  assert(!tao_single_image("missing"));
  const int fd = open("entry", O_CREAT | O_EXCL | O_WRONLY, 0500);
  assert(fd >= 0 && !close(fd));
  assert(tao_single_image("entry"));
  assert(!link("entry", "clone") && !tao_single_image("entry") && !tao_single_image("clone"));
  assert(!unlink("clone") && tao_single_image("entry"));
  assert(!symlink("entry", "alias") && !tao_single_image("alias"));
  assert(!chmod("entry", 0700) && !tao_single_image("entry"));
}

void CheckCompositor() {
  using namespace tao_browser::macos;
  for (auto low : {"Macmini6,2", "Macmini7,1", "MacBookAir7,2", "MacBook8,1",
                   "MacBookPro12,1", "iMac16,2"}) assert(BelowMetalFloor(low));
  for (auto keep : {"Macmini8,1", "Macmini10,1", "MacBookAir8,1", "MacBook9,1",
                    "MacBookPro13,1", "iMac17,1", "iMacPro1,1", "MacPro6,1", "VirtualMac2,1",
                    "Macmini", "Macmini06,2", "Macmini6,2x", "Macmini6,0", "Macmini6,",
                    "Macmini6,2,1", "Macmini6,4294967296", ""}) assert(!BelowMetalFloor(keep));
  assert(!BelowMetalFloor(std::string_view("Macmini6,2\0", 11)));
  for (bool ordinary : {false, true}) {
    Flags metal, cpu;
    ConfigureCompositor(metal, false, ordinary);
    ConfigureCompositor(cpu, true, ordinary);
    const Flags hardware{{{"use-angle", "metal"}, {"use-gl", "angle"}}};
    Flags expected{{{"use-gl", "disabled"}, {"disable-3d-apis", ""},
                    {"disable-gpu-rasterization", ""}, {"disable-gpu-compositing", ""}}};
    if (ordinary) {
      expected.AppendSwitch("disable-webgl");
      expected.AppendSwitch("disable-webgl2");
    }
    assert(metal.switches == hardware.switches);
    assert(cpu.switches == expected.switches);
  }
}
}  // namespace

int main() {
  CheckCompositor();
  CheckImage();
  using tao_browser::macos::EngineBundlePath;
  const std::string runtime = "/.cef-runtime-a93d7eb1-1886-4173-af8d-fa0271d158d9";
  const std::string executable = "/Contents/MacOS/taomni_browser";
  for (std::string profile : {"com.taomni.app", "com.taomni.app.qa"}) {
    const auto data = "/Users/test/Library/Application Support/" + profile +
                      "/plugins/tao-browser/data";
    const auto temporary = data + "/volatile/c9fd47bf-481d-4f4e-ac49-7bf983e67f61";
    const auto check = [&](const std::string& parent, bool diagnostic) {
      const auto cache = parent + "/cef";
      const auto app = parent + runtime + (diagnostic ? "/diagnostic" : "") + "/taomni_browser.app";
      const auto image = app + executable;
      assert(EngineBundlePath(image, cache, diagnostic) == app);
      assert(EngineBundlePath(image, cache, !diagnostic).empty());
      assert(EngineBundlePath(image, cache + "/Default", diagnostic).empty());
      assert(EngineBundlePath(image, parent + "/sibling/cef", diagnostic).empty());
      assert(EngineBundlePath(image + ".other", cache, diagnostic).empty());
      assert(EngineBundlePath(app + "/Contents/Frameworks/taomni_browser Helper.app"
                                    "/Contents/MacOS/taomni_browser Helper", cache, diagnostic).empty());
      assert(EngineBundlePath(image.substr(1), cache.substr(1), diagnostic).empty());
      assert(EngineBundlePath("/a/.." + image, "/a/.." + cache, diagnostic).empty());
      auto invalid = image;
      invalid[invalid.find(runtime) + runtime.size() - 1] = '/';
      assert(EngineBundlePath(invalid, cache, diagnostic).empty());
      assert(EngineBundlePath(parent + "/taomni_browser.app" + executable, cache, diagnostic).empty());
    };
    check(data, false);
    check(data + "/engines/c260020e-2949-43a1-a311-8585c70f020e", false);
    check(temporary, false);
    check(temporary, true);
  }
}
