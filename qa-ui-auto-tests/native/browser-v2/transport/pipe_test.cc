#include "transport.h"
#include <chrono>
#include <thread>
#include <string_view>

#ifdef _WIN32
#include <windows.h>
#include <memory>
#include <string>
#endif

using namespace std::chrono_literals;

#ifdef _WIN32
namespace {
// Match the installed session. Unlike the anonymous pipes in the other
// tests, the reader and writer here share a single synchronous handle.
int Duplex(std::string_view mode) {
  const auto name = LR"(\\.\pipe\TaomniTransportTest-)" + std::to_wstring(GetCurrentProcessId());
  HANDLE server = CreateNamedPipeW(name.c_str(), PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
      PIPE_REJECT_REMOTE_CLIENTS | PIPE_NOWAIT, 1, 131072, 262144, 0, nullptr);
  if (server == INVALID_HANDLE_VALUE) return 10;
  std::unique_ptr<void, decltype(&CloseHandle)> owner(server, CloseHandle);
  HANDLE client = CreateFileW(name.c_str(), GENERIC_READ | GENERIC_WRITE, 0, nullptr,
      OPEN_EXISTING, SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION, nullptr);
  if (client == INVALID_HANDLE_VALUE) return 11;
  std::unique_ptr<void, decltype(&CloseHandle)> data(client, CloseHandle);
  if (!SetStdHandle(STD_INPUT_HANDLE, client) ||
      !SetStdHandle(STD_OUTPUT_HANDLE, client)) return 11;
  tao_browser::Transport transport;
  if (!transport.Bind()) return 12;
  DWORD state = 0;
  if (!GetNamedPipeHandleStateW(client, &state, nullptr, nullptr, nullptr, nullptr, 0) ||
      state != (PIPE_READMODE_BYTE | PIPE_NOWAIT)) return 13;

  std::vector<uint8_t> payload(2 * 1024 * 1024 + 17);
  for (size_t i = 0; i < payload.size(); ++i) payload[i] = static_cast<uint8_t>(i % 251);
  const auto start = std::chrono::steady_clock::now();
  const auto deadline = start + 5s;
  if (!transport.Send(7, payload)) return 14;
  DWORD available = 0;
  do {
    if (transport.Failed() || std::chrono::steady_clock::now() >= deadline ||
        !PeekNamedPipe(server, nullptr, 0, nullptr, &available, nullptr)) return 15;
    std::this_thread::sleep_for(1ms);
  } while (available < 3 * 65536 + 8);
  std::this_thread::sleep_for(40ms);
  if (transport.Drained()) return 16;
  if (mode == "duplex-cancel") return 0;  // destructor must join with an unread pipe
  if (mode == "duplex-close") {
    owner.reset();
    while (!transport.Failed() && std::chrono::steady_clock::now() < deadline)
      std::this_thread::sleep_for(1ms);
    return transport.Failed() ? 0 : 18;
  }
  if (mode == "duplex-timeout") {
    while (!transport.Failed() && std::chrono::steady_clock::now() < start + 12s)
      std::this_thread::sleep_for(10ms);
    return transport.Failed() && !transport.Drained() &&
        std::chrono::steady_clock::now() >= start + 9900ms ? 0 : 23;
  }

  // Chromium must still be able to service the reverse direction while
  // the supervisor is deliberately withholding the next frame.
  const uint8_t request[] = {5, 0, 0, 0, 9, 8, 7, 6, 5};
  DWORD sent = 0;
  std::vector<uint8_t> command;
  if (!WriteFile(server, request, 2, &sent, nullptr) || sent != 2 ||
      transport.Poll(command) != tao_browser::Transport::Read::Waiting ||
      !WriteFile(server, request + 2, 7, &sent, nullptr) || sent != 7 ||
      transport.Poll(command) != tao_browser::Transport::Read::Complete ||
      command != std::vector<uint8_t>({9, 8, 7, 6, 5}) || transport.Drained()) return 19;

  std::vector<uint8_t> actual(payload.size() + 8);
  size_t offset = 0;
  while (offset < actual.size() || !transport.Drained()) {
    if (transport.Failed() || std::chrono::steady_clock::now() >= deadline ||
        !PeekNamedPipe(server, nullptr, 0, nullptr, &available, nullptr) ||
        available > actual.size() - offset) return 20;
    if (!available) {
      std::this_thread::sleep_for(1ms);
      continue;
    }
    DWORD count = 0;
    if (!ReadFile(server, actual.data() + offset, available, &count, nullptr) || !count) return 21;
    offset += count;
  }
  // Little-endian wire length is payload size plus the 4-byte surface ID.
  payload.insert(payload.begin(), {21, 0, 32, 0, 7, 0, 0, 0});
  return actual == payload ? 0 : 22;
}
}  // namespace
#endif

int main(int argc, char** argv) {
#ifdef _WIN32
  if (argc == 2 && std::string_view(argv[1]).starts_with("duplex")) return Duplex(argv[1]);
#endif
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
