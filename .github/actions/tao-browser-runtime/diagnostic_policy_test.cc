#include <cassert>
#include <initializer_list>
#include <string_view>

// Model Darwin's utility role names even on the Linux contract runner.
#ifdef __linux__
#undef __linux__
#endif
#include "macos/diagnostic_policy.h"

using tao_browser::Role;

Role parse(std::initializer_list<const char*> flags) {
  return tao_browser::macos::DiagnosticRole(static_cast<int>(flags.size()), flags.begin());
}

int main() {
  assert(parse({"helper", "--type=renderer", "--no-sandbox"}) == Role::Renderer);
  assert(parse({"helper", "--no-sandbox", "--type=gpu-process"}) == Role::Gpu);
  assert(parse({"helper", "--type=utility", "--no-sandbox",
                "--utility-sub-type=network.mojom.NetworkService",
                "--service-sandbox-type=network"}) == Role::Network);
  assert(parse({"helper", "--type=utility", "--no-sandbox",
                "--utility-sub-type=storage.mojom.StorageService",
                "--service-sandbox-type=service"}) == Role::Storage);
  assert(parse({"helper", "--type=utility", "--no-sandbox",
                "--utility-sub-type=network.mojom.NetworkService",
                "--service-sandbox-type=none"}) == Role::Refused);
  assert(parse({"helper", "--type=utility", "--no-sandbox",
                "--utility-sub-type=audio.mojom.AudioService",
                "--service-sandbox-type=audio"}) == Role::Refused);
  assert(parse({"helper", "--type=renderer"}) == Role::Refused);
  assert(parse({"helper", "--type=renderer", "--no-sandbox=0"}) == Role::Refused);
  for (auto* flag : {"--type=renderer", "--no-sandbox", "--use-fake-device-for-media-stream",
                     "--ignore-certificate-errors", "--enable-media-stream", "--disable-web-security",
                     "--remote-debugging-port=9222", "--single-process", "--renderer-cmd-prefix=bad",
                     "--utility-sub-type=network.mojom.NetworkService", "--tao-native-transport"}) {
    assert(parse({"helper", "--type=renderer", "--no-sandbox", flag}) == Role::Refused);
  }
}
