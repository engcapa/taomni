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
#include <poll.h>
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

bool WriteAll(std::span<const uint8_t> bytes, const std::atomic<bool>& stop) {
#ifdef _WIN32
  const HANDLE output = GetStdHandle(STD_OUTPUT_HANDLE);
  const bool duplex = output == GetStdHandle(STD_INPUT_HANDLE);
  // Bound the entire write, including short writes. The supervisor keeps
  // its independent renderer and session deadlines throughout a stall.
  const auto deadline = GetTickCount64() + 10000;
#endif
  while (!bytes.empty()) {
    if (stop.load()) return false;
#ifdef _WIN32
    if (duplex && GetTickCount64() >= deadline) return false;
    DWORD written = 0;
    const auto count = static_cast<DWORD>(std::min<size_t>(bytes.size(), 65536));
    if (!WriteFile(output, bytes.data(), count, &written, nullptr)) {
      // ERROR_NO_DATA can also mean the peer is closing. Never retry a
      // broken pipe, an ambiguous partial write or a failed liveness check.
      DWORD available = 0;
      if (!duplex || GetLastError() != ERROR_NO_DATA || written ||
          !PeekNamedPipe(output, nullptr, 0, nullptr, &available, nullptr)) return false;
    }
    if (written > count) return false;
    if (!written) {
      if (!duplex) return false;
      Sleep(1);
      continue;
    }
#else
    auto written = write(STDOUT_FILENO, bytes.data(), bytes.size());
    if (written < 0 && errno == EINTR) continue;
    if (written < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) {
      pollfd state{STDOUT_FILENO, POLLOUT, 0};
      if (poll(&state, 1, 25) < 0 && errno != EINTR) return false;
      continue;
    }
    if (written <= 0) return false;
#endif
    bytes = bytes.subspan(static_cast<size_t>(written));
  }
  return true;
}
}  // namespace

Transport::~Transport() {
  if (!writer_.joinable()) return;
  {
    std::lock_guard lock(mutex_);
    stop_ = true;
  }
  ready_.notify_one();
#ifdef _WIN32
  // A pipe peer may have stopped reading. A write can start between the
  // stop check and cancellation. Repeat until the dedicated writer exits.
  auto worker = writer_.native_handle();
  while (WaitForSingleObject(worker, 10) == WAIT_TIMEOUT) CancelSynchronousIo(worker);
#endif
  writer_.join();
}

bool Transport::ProtectHandles() {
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
    const int flags = fcntl(fd, F_GETFL);
    if (flags < 0 || fcntl(fd, F_SETFL, flags | O_NONBLOCK) != 0) return false;
  }
#endif
  return true;
}

bool Transport::Bind() {
  if (writer_.joinable() || !ProtectHandles()) return false;
#ifdef _WIN32
  // The installed session shares one synchronous byte pipe between the
  // frame writer and Chromium's UI/IO threads. A blocking WriteFile can
  // serialize even PeekNamedPipe behind it while the supervisor withholds
  // frames for a renderer's pre-lockdown synchronous browser request.
  // Leave the separate control pipe, diagnostic and split handles alone.
  const HANDLE data = GetStdHandle(STD_OUTPUT_HANDLE);
  if (data == GetStdHandle(STD_INPUT_HANDLE)) {
    DWORD mode = PIPE_READMODE_BYTE | PIPE_NOWAIT;
    if (!SetNamedPipeHandleState(data, &mode, nullptr, nullptr)) return false;
  }
#else
  if (signal(SIGPIPE, SIG_IGN) == SIG_ERR) return false;
#endif
  writer_ = std::thread(&Transport::Pump, this);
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
  return Enqueue(surface, {data.begin(), data.end()});
}

bool Transport::Enqueue(uint32_t surface, std::vector<uint8_t> data) {
  std::lock_guard lock(mutex_);
  if (!writer_.joinable() || stop_ || failed_ || data.empty() ||
      data.size() > 4096u * 4096u * 4u + 28u || queue_.size() >= 128 ||
      buffered_ + data.size() > 96u * 1024u * 1024u) return false;
  buffered_ += data.size();
  queue_.push_back({surface, std::move(data)});
  ready_.notify_one();
  return true;
}

bool Transport::Drained() {
  std::lock_guard lock(mutex_);
  return buffered_ == 0;
}

void Transport::Pump() {
  for (;;) {
    std::unique_lock lock(mutex_);
    ready_.wait(lock, [this] { return stop_ || !queue_.empty(); });
    if (stop_) return;
    auto packet = std::move(queue_.front());
    queue_.pop_front();
    lock.unlock();
    uint8_t header[8];
    for (int i = 0; i < 4; ++i) {
      header[i] = static_cast<uint8_t>((packet.bytes.size() + 4) >> (8 * i));
      header[i + 4] = static_cast<uint8_t>(packet.surface >> (8 * i));
    }
    if (!WriteAll(header, stop_) || !WriteAll(packet.bytes, stop_)) {
      failed_ = true;
      return;
    }
    lock.lock();
    buffered_ -= packet.bytes.size();
  }
}

bool Transport::Signal(uint32_t surface, const char* event) {
  return Send(surface, {reinterpret_cast<const uint8_t*>(event), std::strlen(event)});
}
}  // namespace tao_browser
