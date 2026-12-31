#include "transport.h"

#include <algorithm>
#include <array>
#include <cstring>
#include <utility>

#ifdef _WIN32
#include <windows.h>
#else
#include <cerrno>
#include <fcntl.h>
#include <signal.h>
#include <sys/stat.h>
#include <unistd.h>
#endif

namespace tao_browser {
namespace {
uint32_t Decode(const uint8_t* data) {
  uint32_t result = 0;
  for (int i = 0; i < 4; ++i) result |= uint32_t(data[i]) << (i * 8);
  return result;
}

bool WriteAll(std::span<const uint8_t> bytes) {
  while (!bytes.empty()) {
#ifdef _WIN32
    DWORD written = 0;
    const auto count = static_cast<DWORD>(std::min<size_t>(bytes.size(), 65536));
    if (!WriteFile(GetStdHandle(STD_OUTPUT_HANDLE), bytes.data(), count, &written, nullptr)
        || !written) return false;
#else
    auto written = write(STDOUT_FILENO, bytes.data(), bytes.size());
    if (written < 0 && errno == EINTR) continue;
    if (written <= 0) return false;
#endif
    bytes = bytes.subspan(static_cast<size_t>(written));
  }
  return true;
}
}  // namespace

bool Transport::Bind() {
#ifdef _WIN32
  for (auto id : {STD_INPUT_HANDLE, STD_OUTPUT_HANDLE}) {
    HANDLE handle = GetStdHandle(id);
    if (GetFileType(handle) != FILE_TYPE_PIPE ||
        !SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0)) return false;
  }
#else
  for (const int fd : {STDIN_FILENO, STDOUT_FILENO}) {
    struct stat st{};
    if (fstat(fd, &st) != 0 || !S_ISFIFO(st.st_mode) || fcntl(fd, F_SETFD, FD_CLOEXEC) != 0)
      return false;
  }
  const int flags = fcntl(STDIN_FILENO, F_GETFL);
  if (flags < 0 || fcntl(STDIN_FILENO, F_SETFL, flags | O_NONBLOCK) != 0 ||
      signal(SIGPIPE, SIG_IGN) == SIG_ERR) return false;
#endif
  return true;
}

Transport::Read Transport::Poll(std::vector<uint8_t>& message) {
  std::array<uint8_t, 8192> block;
  for (;;) {
    const size_t missing = (length_ ? length_ : 4u) - incoming_.size();
    const auto limit = std::min(missing, block.size());
#ifdef _WIN32
    DWORD available = 0, count = 0;
    HANDLE pipe = GetStdHandle(STD_INPUT_HANDLE);
    if (!PeekNamedPipe(pipe, nullptr, 0, nullptr, &available, nullptr)) return Read::Lost;
    if (!available) return Read::Waiting;
    if (!ReadFile(pipe, block.data(), std::min<DWORD>(available, static_cast<DWORD>(limit)),
                  &count, nullptr) || !count) return Read::Lost;
#else
    const auto count = read(STDIN_FILENO, block.data(), limit);
    if (count < 0 && errno == EINTR) continue;
    if (count < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) return Read::Waiting;
    if (count <= 0) return Read::Lost;
#endif
    incoming_.insert(incoming_.end(), block.data(), block.data() + count);
    if (incoming_.size() != (length_ ? length_ : 4u)) continue;
    if (!length_) {
      length_ = Decode(incoming_.data());
      if (length_ < 5 || length_ > 65540) return Read::Lost;
      incoming_.clear();
      continue;
    }
    message = std::move(incoming_);
    incoming_.clear();
    length_ = 0;
    return Read::Complete;
  }
}

bool Transport::Send(uint32_t surface, std::span<const uint8_t> data) {
  if (data.empty() || data.size() > 4096u * 4096u * 4u + 28u) return false;
  uint8_t header[8];
  for (int i = 0; i < 4; ++i) {
    header[i] = static_cast<uint8_t>((data.size() + 4) >> (8 * i));
    header[i + 4] = static_cast<uint8_t>(surface >> (8 * i));
  }
  return WriteAll(header) && WriteAll(data);
}

bool Transport::Signal(uint32_t surface, const char* event) {
  return Send(surface, {reinterpret_cast<const uint8_t*>(event), std::strlen(event)});
}
}  // namespace tao_browser
