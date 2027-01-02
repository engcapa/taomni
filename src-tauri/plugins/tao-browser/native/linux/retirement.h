// The stock Chromium broker terminates when its private service channel
// closes. The browser may already have returned its shutdown receipt when
// PID 1 inherits the broker. Accept only the supervisor's audited pidfds.
#pragma once

#include <array>
#include <cerrno>
#include <cstring>
#include <sys/socket.h>
#include <sys/wait.h>
#include <unistd.h>

namespace tao_browser::linux_host {
class StockRetirement {
 public:
  explicit StockRetirement(int control) : control_(control) {}

  bool Broker(const siginfo_t& child) {
    if (control_ < 0 || child.si_code != CLD_EXITED || child.si_status != 1) return false;
    if (!armed_ && !Receive()) return false;
    for (int& fd : brokers_) {
      if (fd < 0) continue;
      // P_PIDFD (Linux 5.4) resolves the *same kernel task*, including
      // across PID namespaces. PIDs or signals alone are never authority.
      siginfo_t info{};
      constexpr auto by_pidfd = static_cast<idtype_t>(3);
      if (waitid(by_pidfd, fd, &info, WEXITED | WNOHANG | WNOWAIT) == 0 &&
          info.si_pid == child.si_pid && info.si_code == child.si_code &&
          info.si_status == child.si_status) {
        if (close(fd)) return false;
        fd = -1;
        return true;
      }
    }
    return false;
  }

 private:
  bool Receive() {
    char tag = 0;
    iovec io{&tag, 1};
    alignas(cmsghdr) std::array<unsigned char, CMSG_SPACE(sizeof(brokers_))> bytes{};
    msghdr message{};
    message.msg_iov = &io;
    message.msg_iovlen = 1;
    message.msg_control = bytes.data();
    message.msg_controllen = bytes.size();
    if (recvmsg(control_, &message, MSG_DONTWAIT | MSG_CMSG_CLOEXEC) != 1 || tag != 'F' ||
        message.msg_flags & (MSG_CTRUNC | MSG_TRUNC)) return false;
    auto* hdr = CMSG_FIRSTHDR(&message);
    if (!hdr || hdr->cmsg_level != SOL_SOCKET || hdr->cmsg_type != SCM_RIGHTS ||
        hdr->cmsg_len != CMSG_LEN(sizeof(brokers_)) || CMSG_NXTHDR(&message, hdr)) return false;
    std::memcpy(brokers_.data(), CMSG_DATA(hdr), sizeof(brokers_));
    armed_ = true;
    return true;
  }

  int control_;
  bool armed_ = false;
  std::array<int, 2> brokers_{-1, -1};
};
}  // namespace tao_browser::linux_host
