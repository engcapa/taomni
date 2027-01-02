#pragma once

#include "include/cef_render_handler.h"

#include <algorithm>
#include <cstdint>
#include <cstring>
#include <vector>

namespace tao_browser {

// CEF paints form-control popups (for example <select>) in a separate
// premultiplied BGRA buffer. The buffer belongs to CEF only during OnPaint.
// Clip the popup to this page even when a menu opens above the viewport.
class PagePopup {
 public:
  void Show(bool open) {
    open_ = open;
    if (!open) {
      box_ = CefRect();
      pixels_.clear();
      composed_.clear();
    }
  }

  void Resize(const CefRect& rect) {
    pixels_.clear();
    box_ = rect;
  }

  bool Paint(const void* pixels, int width, int height) {
    if (!open_ || !pixels || width != box_.width || height != box_.height ||
        width <= 0 || height <= 0 || width > 4096 || height > 4096 ||
        width * height > 4 * 1024 * 1024) return false;
    const auto* begin = static_cast<const uint8_t*>(pixels);
    pixels_.assign(begin, begin + width * height * 4);
    return true;
  }

  const void* Compose(const void* pixels, int width, int height) {
    if (!open_ || !pixels || pixels_.empty() ||
        width <= 0 || height <= 0 || width > 4096 || height > 4096 ||
        box_.x >= width || box_.y >= height || box_.x <= -box_.width ||
        box_.y <= -box_.height) return pixels;
    const int x0 = std::max(0, box_.x), y0 = std::max(0, box_.y);
    const int x1 = std::min(width, box_.x + box_.width);
    const int y1 = std::min(height, box_.y + box_.height);
    const auto* view = static_cast<const uint8_t*>(pixels);
    composed_.assign(view, view + width * height * 4);
    for (int y = y0; y < y1; ++y) {
      auto* out = composed_.data() + (y * width + x0) * 4;
      auto* in = pixels_.data() + ((y - box_.y) * box_.width + x0 - box_.x) * 4;
      for (int x = x0; x < x1; ++x, out += 4, in += 4) {
        const int alpha = in[3];
        for (int c = 0; c < 3; ++c)
          out[c] = std::min(255, in[c] + (out[c] * (255 - alpha) + 127) / 255);
        out[3] = 255;
      }
    }
    return composed_.data();
  }

 private:
  bool open_ = false;
  CefRect box_;
  std::vector<uint8_t> pixels_, composed_;
};

}  // namespace tao_browser
