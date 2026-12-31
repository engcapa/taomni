#pragma once

#include <cstdint>
#include <span>
#include <vector>

namespace tao_browser {
// One private pair of anonymous pipes supplied at process creation. Neither
// renderer nor child helpers receive a path, listener, command line or token.
class Transport final {
 public:
  bool Bind();
  enum class Read { Waiting, Complete, Lost };
  Read Poll(std::vector<uint8_t>& message);
  bool Send(uint32_t surface, std::span<const uint8_t> data);
  bool Signal(uint32_t surface, const char* event);

 private:
  std::vector<uint8_t> incoming_;
  uint32_t length_ = 0;
};
}  // namespace tao_browser
