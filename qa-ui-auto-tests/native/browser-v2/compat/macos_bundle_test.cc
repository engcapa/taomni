#include "macos/bundle_path.h"

#include <cassert>
#include <string>

int main() {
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
