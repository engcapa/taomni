// A bounded, non-interactive CEF paint observation. No shared texture or URL.
#pragma once

#include <algorithm>
#include <cstddef>
#include <cstdint>
#include <cerrno>
#include <fcntl.h>
#include <sys/stat.h>
#include <unistd.h>

namespace qa::windowless {
constexpr int kWidth = 800;
constexpr int kHeight = 500;
constexpr unsigned kRate = 30;
constexpr size_t kBytes = 4u * kWidth * kHeight;
constexpr char kSurface[] = "/run/taomni-cef-qa/windowless.bgra";

template <typename Rect>
inline bool valid(const Rect& rect) {
  return rect.x >= 0 && rect.x < kWidth && rect.y >= 0 && rect.y < kHeight &&
         rect.width > 0 && rect.width <= kWidth - rect.x &&
         rect.height > 0 && rect.height <= kHeight - rect.y;
}

template <typename Rect>
inline bool layout(int width, int height, size_t count, const Rect* dirty) {
  if (width != kWidth || height != kHeight || count == 0 || count > 256 || !dirty) return false;
  for (size_t index = 0; index < count; ++index) {
    if (!valid(dirty[index])) return false;
  }
  return true;
}

inline bool white(const void* data) {
  auto bytes = static_cast<const std::uint8_t*>(data);
  return bytes && std::all_of(bytes, bytes + kBytes, [](auto v) { return v == 255; });
}

inline bool write_view(int fd, const void* buffer) {
  struct stat info{};
  if (fstat(fd, &info) || !S_ISREG(info.st_mode) || info.st_uid != getuid() ||
      info.st_nlink != 1 || info.st_size != 0 || (info.st_mode & 07777) != 0600 ||
      !white(buffer)) return false;
  auto data = static_cast<const std::uint8_t*>(buffer);
  size_t written = 0;
  while (written < kBytes) {
    const auto count = write(fd, data + written, kBytes - written);
    if (count < 0 && errno == EINTR) continue;
    if (count <= 0) return false;
    written += static_cast<size_t>(count);
  }
  return !fstat(fd, &info) && info.st_size == static_cast<off_t>(kBytes) &&
         info.st_nlink == 1 && fdatasync(fd) == 0;
}

// Make a single copy during OnPaint, never retain a pointer owned by CEF.
// A fresh state directory is mandatory for each application generation.
inline bool record(const void* buffer) {
  const int fd = open(kSurface, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0600);
  if (fd < 0) return false;
  const bool ok = write_view(fd, buffer);
  return close(fd) == 0 && ok;
}

// In the software path CEF InvalidateInternal can synchronously replay the
// display buffer. Wait for a real compositor callback *before* requesting
// that replay. Neither the early callback nor a load event can publish it.
struct PaintOrder {
  bool primed = false;
  bool invalidated = false;
  bool observed = false;

  bool request(bool loaded) {
    if (!primed || !loaded || invalidated) return false;
    invalidated = true;
    return true;
  }

  template <typename Writer>
  bool on_paint(const void* pixels, Writer write) {
    if (!invalidated) {
      primed = white(pixels);
      return true;
    }
    if (!primed || !white(pixels)) return false;
    if (observed) return true;
    observed = write(pixels);
    return observed;
  }
};
}  // namespace qa::windowless
