#include "network_policy.h"

#include <cassert>

int main() {
  constexpr auto all =
      "NetworkServiceSandbox,NetworkServiceSyscallFilter,NetworkServiceFileAllowlist";
  using qa::network_features;
  assert(network_features("", "") == all);
  assert(network_features(all, "Unrelated") == all);
  assert(network_features("Other<Study,NetworkServiceSandbox", "SomethingElse") ==
         std::string("Other<Study,") + all);
  assert(network_features("", "NetworkServiceInProcess") == all);
  for (std::string name : {"NetworkServiceSandbox", "NetworkServiceSyscallFilter",
                           "NetworkServiceFileAllowlist"}) {
    assert(!network_features("Existing", name));
    assert(!network_features(name, "Other," + name));
    assert(!network_features(name + "," + name, ""));
    assert(!network_features(name + "<Trial", ""));
    assert(!network_features("", name + ":param/value"));
  }
  for (std::string name : {"A,,B", "A,", ",B", "A B", "A\tB", "A\nB"}) {
    assert(!network_features(name, ""));
    assert(!network_features("", name));
  }
  assert(!network_features("NetworkServiceInProcess", ""));
  assert(!network_features("A,NetworkServiceInProcess<Study,B", ""));
  assert(!network_features(std::string_view("A\0B", 3), ""));
  assert(qa::without_webgpu("", "") == "WebGPUService");
  assert(qa::without_webgpu("Preserved", "A,B") == "A,B,WebGPUService");
  assert(qa::without_webgpu("", "A,WebGPUService,B") == "A,WebGPUService,B");
  assert(!qa::without_webgpu("WebGPUService", ""));
  assert(!qa::without_webgpu("A,WebGPUService<Trial", ""));
  assert(!qa::without_webgpu("A", "WebGPUService:source/test"));
  assert(!qa::without_webgpu("", "WebGPUService,WebGPUService"));
  assert(!qa::without_webgpu("", "NetworkServiceSandbox"));
  assert(!qa::without_webgpu("", "A,,B"));
  return 0;
}
