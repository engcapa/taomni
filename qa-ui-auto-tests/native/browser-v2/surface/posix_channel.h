#pragma once

#include "qa_surface_command.h"

#include <cerrno>
#include <charconv>
#include <cstdlib>
#include <cstring>
#include <fcntl.h>
#include <string>
#include <sys/socket.h>
#include <sys/stat.h>
#include <unistd.h>

#ifdef __APPLE__
#include <sys/un.h>
#else
#include "../linux/channel.h"
#endif

namespace qa::surface {

// The signed runner prepares an empty 0700 working directory, socketpair
// and an independent browser profile. Never interpret paths from a packet.
class Link final {
 public:
  bool Open() {
    struct stat root{};
    parent_ = getppid();
    if (parent_ <= 1 || !getuid() || getuid() != geteuid() || getgid() != getegid() ||
        stat(".", &root) || root.st_uid != getuid() || (root.st_mode & 07777) != 0700) return false;
#ifdef __APPLE__
    const auto* value = getenv("TAOMNI_CEF_QA_CHANNEL");
    if (!value) return false;
    const auto* end = value + strlen(value);
    auto parsed = std::from_chars(value, end, fd_);
    if (parsed.ec != std::errc{} || parsed.ptr != end || fd_ < 3 || fd_ >= 4096 ||
        unsetenv("TAOMNI_CEF_QA_CHANNEL") || fcntl(fd_, F_SETFD, FD_CLOEXEC)) return false;
    uid_t uid;
    gid_t gid;
    pid_t peer;
    int enabled = 1;
    socklen_t size = sizeof(peer);
    if (getpeereid(fd_, &uid, &gid) || uid != getuid() || gid != getgid() ||
        getsockopt(fd_, SOL_LOCAL, LOCAL_PEERPID, &peer, &size) || size != sizeof(peer) ||
        peer != parent_ || setsockopt(fd_, SOL_SOCKET, SO_NOSIGPIPE, &enabled, sizeof(enabled))) return false;
#else
    fd_ = inherited_socket(kClient);
#endif
    int type = 0;
    socklen_t size_type = sizeof(type);
    struct sockaddr_storage address{};
    socklen_t length = sizeof(address);
    return getpeername(fd_, reinterpret_cast<sockaddr*>(&address), &length) == 0 &&
           address.ss_family == AF_UNIX &&
           getsockopt(fd_, SOL_SOCKET, SO_TYPE, &type, &size_type) == 0 &&
           type == SOCK_STREAM && parent_ == getppid();
  }

  bool Send(std::string line) const {
    line += '\n';
#ifdef __APPLE__
    constexpr int flags = MSG_DONTWAIT;
#else
    constexpr int flags = MSG_DONTWAIT | MSG_NOSIGNAL;
#endif
    return line.size() <= 128 && getppid() == parent_ &&
           send(fd_, line.data(), line.size(), flags) == static_cast<ssize_t>(line.size());
  }

  char Poll(Command& cmd) {
    if (parent_ != getppid()) return '!';
    const auto count = recv(fd_, bytes_ + used_, sizeof(bytes_) - used_, MSG_DONTWAIT);
    if (count < 0 && (errno == EWOULDBLOCK || errno == EAGAIN || errno == EINTR)) return 0;
    if (count <= 0) return '!';
    used_ += static_cast<size_t>(count);
    if (used_ != sizeof(bytes_)) return 0;
    used_ = 0;
    memcpy(&cmd, bytes_ + 1, sizeof(cmd));
    if (bytes_[0] == 'W') return cmd.Valid() ? 'W' : '!';
    for (size_t i = 1; i < sizeof(bytes_); ++i) {
      if (bytes_[i]) return '!';
    }
    return bytes_[0] == 'H' || bytes_[0] == 'Q' || bytes_[0] == 'F' ? bytes_[0] : '!';
  }

  static bool Publish(const void* pixels) {
    int fd = openat(directory_, "view.bgra", O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC | O_NOFOLLOW, 0600);
    if (fd < 0) return false;
    constexpr size_t size = 800 * 500 * 4;
    size_t total = 0;
    while (total < size) {
      const auto count = write(fd, static_cast<const char*>(pixels) + total, size - total);
      if (count < 0 && errno == EINTR) continue;
      if (count <= 0) break;
      total += static_cast<size_t>(count);
    }
    return close(fd) == 0 && total == size;
  }

  static bool BindOutput() {
    if (directory_ != -1) return false;
    directory_ = open(".", O_RDONLY | O_DIRECTORY | O_CLOEXEC | O_NOFOLLOW);
    struct stat dir{};
    return directory_ >= 0 && !fstat(directory_, &dir) && S_ISDIR(dir.st_mode) &&
           dir.st_uid == getuid() && (dir.st_mode & 0777) == 0700;
  }

  ~Link() {
    if (fd_ >= 0) close(fd_);
    if (directory_ >= 0) close(directory_);
    directory_ = -1;
  }

 private:
  inline static int directory_ = -1;
  pid_t parent_ = 0;
  int fd_ = -1;
  size_t used_ = 0;
  char bytes_[1 + sizeof(Command)]{};
};

}  // namespace qa::surface
