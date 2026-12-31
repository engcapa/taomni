// Linux x86-64 hardware blank client. No geometry, navigation or file
// name from the channel. The observer can only lock, paint and close.
#pragma once

#include "../role_policy.h"

#include <mutex>
#include <optional>

namespace qa::iris {
class ClientLink {
 public:
  bool Open() {
    struct stat root{};
    check(stat(".", &root) == 0 && S_ISDIR(root.st_mode) && root.st_uid == getuid() &&
          (root.st_mode & 07777) == 0700);
    check(roles::display_scope() == roles::DisplayScope::Ordinary);
    const bool hosted = roles::display_marker("/opt/taomni-iris-host");
    check(hosted == roles::parent_is_host());
    parent_ = getppid();
    channel_.emplace(inherited_socket(kClient), parent_);
    channel_->connect_iris(hosted ? "inner" : "direct");
    return getppid() == parent_ && hosted == roles::parent_is_host();
  }

  bool Send(std::string_view line) {
    // Chromium can deliver launch notifications on a different thread.
    std::lock_guard<std::mutex> guard(writes_);
    try {
      check(getppid() == parent_);
      channel_->send(line);
      return true;
    } catch (...) {
      return false;
    }
  }

  char Poll() {
    try {
      check(getppid() == parent_);
      if (!channel_->readable(0)) return 0;
      const auto command = channel_->receive(0);
      if (command == "F" || command == "H" || command == "Q") return command.front();
    } catch (...) {
      // A broken or unauthenticated channel can only request failing closure.
    }
    return '!';
  }

 private:
  pid_t parent_ = 0;
  std::optional<Channel> channel_;
  std::mutex writes_;
};
}  // namespace qa::iris
