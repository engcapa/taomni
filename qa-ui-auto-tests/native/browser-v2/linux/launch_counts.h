// CEF launch requests are supplemental negative evidence. They do not
// identify a live process or attest to its kernel-enforced restrictions.
#pragma once

#include <algorithm>
#include <array>
#include <mutex>
#include <string>
#include <string_view>

namespace qa {
enum class Intent : unsigned {
  Renderer, GPU, Network, Storage, Audio, Decoder, Zygote, Other, Unsafe, Count
};

inline Intent intent(std::string_view type, std::string_view service, std::string_view sandbox) {
  if (sandbox == "none") return Intent::Unsafe;
  if (type == "utility") {
    if (service == "network.mojom.NetworkService") {
      return sandbox == "network" ? Intent::Network : Intent::Unsafe;
    }
    if (service == "storage.mojom.StorageService") return Intent::Storage;
    if (service == "audio.mojom.AudioService") return Intent::Audio;
    if (service == "data_decoder.mojom.DataDecoderService") return Intent::Decoder;
  } else if (service.empty()) {
    if (type == "renderer") return Intent::Renderer;
    if (type == "gpu-process") return Intent::GPU;
    if (type == "zygote") return Intent::Zygote;
  }
  return Intent::Other;
}

class LaunchCounts {
 public:
  using Counts = std::array<unsigned, unsigned(Intent::Count)>;

  void record(Intent role, bool unsafe) {
    std::lock_guard lock(mutex_);
    increment(role);
    if (unsafe && role != Intent::Unsafe) increment(Intent::Unsafe);
  }

  std::string report(bool guarded) const {
    Counts copy;
    {
      std::lock_guard lock(mutex_);
      copy = counters_;
    }
    constexpr char hex[] = "0123456789abcdef";
    std::string result = "pong/";
    for (unsigned count : copy) {
      result += hex[count >> 4];
      result += hex[count & 15];
    }
    result += guarded ? 'g' : 'x';
    return result;
  }

 private:
  mutable std::mutex mutex_;
  Counts counters_{};

  void increment(Intent role) {
    // 255 is a refusal, never wrap to a fresh count.
    auto& n = counters_.at(unsigned(role));
    if (n < 255) ++n;
  }
};

class ReportedLaunches {
 public:
  bool accept(std::string_view message) {
    if (!message.starts_with("pong/") || message.size() != 6 + 2 * counts_.size() ||
        (message.back() != 'g' && message.back() != 'x')) return false;
    constexpr std::string_view hex = "0123456789abcdef";
    LaunchCounts::Counts received{};
    for (size_t n = 0; n < counts_.size(); ++n) {
      auto hi = hex.find(message[5 + 2*n]);
      auto lo = hex.find(message[6 + 2*n]);
      if (hi == hex.npos || lo == hex.npos || hi * 16 + lo < counts_[n]) return false;
      received[n] = unsigned(hi * 16 + lo);
    }
    guarded_ = guarded_ && message.back() == 'g';
    counts_ = received;
    return true;
  }

  bool refused() const {
    return !guarded_ || counts_[unsigned(Intent::Zygote)] != 1 || counts_[unsigned(Intent::Network)] != 1 ||
           !counts_[unsigned(Intent::Renderer)] || !counts_[unsigned(Intent::GPU)] ||
           counts_[unsigned(Intent::Other)] || counts_[unsigned(Intent::Unsafe)] ||
           std::find(counts_.begin(), counts_.end(), 255U) != counts_.end();
  }

 private:
  LaunchCounts::Counts counts_{};
  bool guarded_ = true;
};
}  // namespace qa
