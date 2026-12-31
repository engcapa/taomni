// Test-only control plane for Linux process layout C. No sockets in the filesystem.
#pragma once

#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <sys/prctl.h>
#include <sys/random.h>
#include <sys/socket.h>
#include <unistd.h>

#include <algorithm>
#include <array>
#include <cerrno>
#include <charconv>
#include <cstdlib>
#include <cstring>
#include <stdexcept>
#include <string>
#include <string_view>

namespace qa {
constexpr char kClient[] = "/opt/taomni-cef-qa/taomni_cef_qa";
constexpr char kHost[] = "/opt/taomni-cef-qa/taomni_cef_host_qa";
constexpr char kControl[] = "TAOMNI_CEF_QA_CHANNEL";
constexpr int kStartupMs = 30000;
constexpr int kIdleMs = 10000;

inline void check(bool ok) {
  if (!ok) throw std::runtime_error("QA control rejected");
}

inline std::string challenge() {
  std::array<unsigned char, 16> bytes{};
  check(getrandom(bytes.data(), bytes.size(), 0) == ssize_t(bytes.size()));
  constexpr char hex[] = "0123456789abcdef";
  std::string result;
  for (unsigned char byte : bytes) {
    result += hex[byte >> 4];
    result += hex[byte & 15];
  }
  return result;
}

inline std::string parse_challenge(std::string_view value, std::string_view prefix) {
  check(value.starts_with(prefix));
  value.remove_prefix(prefix.size());
  check(value.size() == 32 && value.find_first_not_of("0123456789abcdef") == value.npos);
  return std::string(value);
}

inline void arm(int fd) {
  const int enable = 1;
  check(setsockopt(fd, SOL_SOCKET, SO_PASSCRED, &enable, sizeof(enable)) == 0);
}

inline int inherited_socket(const char* expected) {
  const pid_t owner = getppid();
  // Both the controller and the small host must arm the child before
  // exec. Re-arming here alone would conceal a gap during library loading.
  int inherited = 0;
  check(owner > 1 && prctl(PR_GET_PDEATHSIG, &inherited, 0, 0, 0) == 0 &&
        inherited == SIGKILL && owner == getppid());
  check(prctl(PR_SET_PDEATHSIG, SIGKILL, 0, 0, 0) == 0 && owner == getppid());
  check(getuid() != 0 && getuid() == geteuid() && getgid() == getegid());
  char path[256]{};
  const auto count = readlink("/proc/self/exe", path, sizeof(path) - 1);
  check(count > 0 && std::string_view(path, count) == expected);

  const char* value = getenv(kControl);
  check(value != nullptr);
  int fd{};
  auto end = value + strlen(value);
  auto result = std::from_chars(value, end, fd);
  check(result.ec == std::errc{} && result.ptr == end && fd >= 3 && fd < 4096);
  check(unsetenv(kControl) == 0 && fcntl(fd, F_SETFD, FD_CLOEXEC) == 0);
  ucred peer{};
  socklen_t length = sizeof(peer);
  check(getsockopt(fd, SOL_SOCKET, SO_PEERCRED, &peer, &length) == 0 &&
        length == sizeof(peer) && peer.pid == owner && peer.uid == getuid() &&
        peer.gid == getgid() && owner == getppid());
  return fd;
}

// The diagnostic has a distinct, authenticated handshake and acknowledgement.
// Only the directly controlled client can enter it. No ambient switch or file
// can downgrade a session that was opened with the normal challenge.
inline bool blank_order_challenge(std::string_view role, std::string_view packet, bool display = false) {
  const auto prefix = display ? "QA2/pid-blank/" : "QA2/gpu-order/";
  if (display) check(packet.starts_with(prefix));
  if (!packet.starts_with(prefix)) return false;
  check(role == "client");
  parse_challenge(packet, prefix);
  return true;
}

// Never reuse a direct challenge under a supervisor. The two links of
// this blank-only comparison have distinct, role-specific challenges.
inline std::string_view hosted_prefix(std::string_view role) {
  check(role == "host" || role == "client");
  return role == "host" ? "QA2/host-pid/" : "QA2/host-client-pid/";
}

class Channel {
 public:
  Channel(int fd, pid_t peer) : fd_(fd), peer_(peer) {
    int type{};
    socklen_t size = sizeof(type);
    check(getsockopt(fd, SOL_SOCKET, SO_TYPE, &type, &size) == 0 && type == SOCK_SEQPACKET);
    arm(fd);
  }
  Channel(const Channel&) = delete;
  Channel& operator=(const Channel&) = delete;
  ~Channel() { close(fd_); }

  [[nodiscard]] bool connect_to_owner(const char* role, bool display = false) {
    auto mine = challenge();
    write_packet(std::string("QA2/") + role + "/" + mine);
    auto packet = read_packet(kStartupMs);
    const bool blank_only = blank_order_challenge(role, packet, display);
    const auto prefix = display ? "QA2/pid-blank/" : blank_only ? "QA2/gpu-order/" : "QA2/owner/";
    auto theirs = parse_challenge(packet, prefix);
    check(theirs != mine);
    session_ = mine + theirs + "/";
    send(display ? "display-blank" : blank_only ? "gpu-order-blank" : "accepted");
    return blank_only;
  }

  void connect_hosted_display(const char* role) {
    const auto prefix = hosted_prefix(role);
    auto mine = challenge();
    write_packet(std::string("QA2/") + role + "/" + mine);
    auto theirs = parse_challenge(read_packet(kStartupMs), prefix);
    check(theirs != mine);
    session_ = mine + theirs + "/";
    send("host-display-blank");
  }

  void accept_client(bool hosted_display = false) {
    auto theirs = parse_challenge(read_packet(kStartupMs), "QA2/client/");
    auto mine = challenge();
    check(theirs != mine);
    write_packet((hosted_display ? std::string(hosted_prefix("client")) : "QA2/owner/") + mine);
    session_ = theirs + mine + "/";
    check(receive(kStartupMs) == (hosted_display ? "host-display-blank" : "accepted"));
  }

#ifdef TAO_LINUX_IRIS
  // Separate authentication domains for the two Iris layouts. Ordinary
  // QA2 and software-display acknowledgements cannot start these sessions.
  void connect_iris(std::string_view role) {
    check(session_.empty() && (role == "direct" || role == "host" || role == "inner"));
    const auto mine = challenge();
    write_packet("QA3/iris/" + std::string(role) + "/" + mine);
    const auto theirs = parse_challenge(read_packet(kStartupMs), "QA3/owner/" + std::string(role) + "/");
    check(theirs != mine);
    session_ = mine + theirs + "/";
    limit_ = 80;
    send("iris-ready");
  }

  // Called only after waitpid. With SO_PASSCRED a zero-length packet
  // still carries ancillary data. Neither that nor a trailer is EOF.
  void expect_iris_eof() const {
    check(!session_.empty() && readable(0));
    char byte{};
    iovec payload{&byte, 1};
    msghdr msg{};
    msg.msg_iov = &payload;
    msg.msg_iovlen = 1;
    check(recvmsg(fd_, &msg, MSG_DONTWAIT) == 0 && !(msg.msg_flags & (MSG_TRUNC | MSG_CTRUNC)));
  }

  void accept_iris() {
    check(session_.empty());
    const auto theirs = parse_challenge(read_packet(kStartupMs), "QA3/iris/inner/");
    const auto mine = challenge();
    check(theirs != mine);
    write_packet("QA3/owner/inner/" + mine);
    session_ = theirs + mine + "/";
    limit_ = 80;
    check(receive(kStartupMs) == "iris-ready");
  }
#endif

  bool readable(int timeout_ms) const {
    pollfd item{fd_, POLLIN, 0};
    int ready;
    do {
      ready = poll(&item, 1, timeout_ms);
    } while (ready < 0 && errno == EINTR);
    check(ready >= 0 && (!ready || (item.revents & POLLIN)));
    return ready > 0;
  }

  void send(std::string_view message) {
    check(!session_.empty() && !message.empty() && message.size() <= limit_);
    write_packet(session_ + std::to_string(++sent_) + "/" + std::string(message));
  }

  std::string receive(int timeout_ms) {
    check(!session_.empty());
    auto header = session_ + std::to_string(++received_) + "/";
    auto packet = read_packet(timeout_ms);
    check(packet.starts_with(header) && packet.size() > header.size() &&
          packet.size() - header.size() <= limit_);
    return packet.substr(header.size());
  }

 private:
  void write_packet(const std::string& packet) const {
    auto count = ::send(fd_, packet.data(), packet.size(), MSG_DONTWAIT | MSG_NOSIGNAL);
    check(count == ssize_t(packet.size()));
  }

  std::string read_packet(int timeout_ms) const {
    check(readable(timeout_ms));
    std::array<char, 160> packet{};
    alignas(cmsghdr) char credentials[CMSG_SPACE(sizeof(ucred))]{};
    iovec payload{packet.data(), packet.size()};
    msghdr msg{};
    msg.msg_iov = &payload;
    msg.msg_iovlen = 1;
    msg.msg_control = credentials;
    msg.msg_controllen = sizeof(credentials);
    auto count = recvmsg(fd_, &msg, MSG_CMSG_CLOEXEC | MSG_DONTWAIT);
    check(count > 0 && !(msg.msg_flags & (MSG_TRUNC | MSG_CTRUNC)));
    auto header = CMSG_FIRSTHDR(&msg);
    check(header && header->cmsg_level == SOL_SOCKET && header->cmsg_type == SCM_CREDENTIALS &&
          header->cmsg_len == CMSG_LEN(sizeof(ucred)) && !CMSG_NXTHDR(&msg, header));
    ucred sender{};
    std::memcpy(&sender, CMSG_DATA(header), sizeof(sender));
    check(sender.pid == peer_ && sender.uid == getuid() && sender.gid == getgid());
    return {packet.data(), size_t(count)};
  }

  const int fd_;
  const pid_t peer_;
  std::string session_;
  unsigned received_ = 0;
  size_t limit_ = 24;
  unsigned sent_ = 0;
};
}  // namespace qa
