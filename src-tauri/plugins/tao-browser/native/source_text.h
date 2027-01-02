#pragma once
#include <array>
#include <atomic>
#include <memory>
#include <string>

namespace tao_browser {

// Raw retention is charged to the engine (one process). Charge whole
// blocks, including spare capacity, and release them on the first overflow.
class SourceBytes {
 public:
  static constexpr size_t kDocument = 4 * 1024 * 1024;
  static constexpr size_t kEngine = 16 * 1024 * 1024;
  SourceBytes() = default;
  SourceBytes(const SourceBytes&) = delete;
  SourceBytes& operator=(const SourceBytes&) = delete;
  ~SourceBytes() { Discard(); }
  bool Append(const void* data, size_t size);
  size_t Pass(const void* input, size_t size, void* output, size_t capacity);
  void Discard();
  bool Available() const { return !discarded_; }
  std::string Read() const;
  static size_t Reserved() { return reserved_.load(); }

 private:
  static constexpr size_t kBlock = 64 * 1024;
  static inline std::atomic<size_t> reserved_{0};
  std::array<std::unique_ptr<char[]>, kDocument / kBlock> blocks_;
  size_t size_ = 0;
  bool discarded_ = false;
};

enum class SourceResult { Ok, Empty, Encoding, TooLarge };
SourceResult DecodeSource(std::string bytes, std::string charset, std::string& utf8);
SourceResult FormatSource(const std::string& utf8, bool wrap, bool dark, std::string& html);
}  // namespace tao_browser
