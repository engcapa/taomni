#include "transport.h"
#include <chrono>
#include <thread>
#include <string_view>

using namespace std::chrono_literals;
int main(int argc, char** argv) {
  tao_browser::Transport transport;
  if (!transport.Bind()) return 1;
  if (argc == 2 && std::string_view(argv[1]) == "saturate") {
    std::vector<uint8_t> large(4096u * 4096u * 4u + 28u);
    if (!transport.Enqueue(5, std::move(large))) return 2;
    std::this_thread::sleep_for(50ms);
    if (transport.Drained() || transport.Enqueue(6, std::vector<uint8_t>(32u * 1024u * 1024u)))
      return 3;
    return 0;
  }
  auto deadline = std::chrono::steady_clock::now() + 5s;
  std::vector<uint8_t> command;
  while (std::chrono::steady_clock::now() < deadline) {
    auto state = transport.Poll(command);
    if (state == tao_browser::Transport::Read::Lost) return 4;
    if (state == tao_browser::Transport::Read::Complete) {
      if (!transport.Send(17, command)) return 5;
      while (std::chrono::steady_clock::now() < deadline) {
        if (transport.Failed()) return 6;
        if (transport.Drained()) return 0;
        std::this_thread::sleep_for(1ms);
      }
      return 7;
    }
    std::this_thread::sleep_for(1ms);
  }
  return 8;
}
