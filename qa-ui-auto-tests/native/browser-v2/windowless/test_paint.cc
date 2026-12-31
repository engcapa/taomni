#include "paint.h"

#include <cassert>
#include <climits>
#include <cstdio>
#include <vector>

using namespace qa::windowless;

struct Rect {
  int x, y, width, height;
};

int main() {
  Rect full{0, 0, kWidth, kHeight};
  assert(layout(kWidth, kHeight, 1, &full));
  assert(!layout(kWidth, kHeight, 0, &full));
  assert(!layout(kWidth, kHeight, 257, &full));
  assert(!layout(kWidth + 1, kHeight, 1, &full));
  assert(!layout<Rect>(kWidth, kHeight, 1, nullptr));
  assert(valid(Rect{kWidth - 1, kHeight - 1, 1, 1}));
  for (Rect bad : {Rect{1, 0, kWidth, 1}, Rect{0, 0, INT_MAX, kHeight}, Rect{0, 1, 1, INT_MAX},
                   Rect{INT_MIN, 0, INT_MAX, 2}, Rect{INT_MAX, INT_MAX, 1, 1},
                   Rect{0, kHeight, 1, 1}, Rect{0, 0, 0, 1}, Rect{0, 0, 1, -1}}) {
    Rect tiles[]{full, bad};
    assert(!layout(kWidth, kHeight, 2, tiles));
  }
  std::vector<unsigned char> pixels(kBytes, 255);
  assert(!white(nullptr) && white(pixels.data()));
  PaintOrder paint;
  int copies = 0;
  auto write = [&](const void*) { return ++copies == 1; };
  assert(!paint.request(true));
  pixels.front() = 0;
  assert(paint.on_paint(pixels.data(), write) && !paint.request(true));
  pixels.front() = 255;
  assert(paint.on_paint(pixels.data(), write) && !paint.request(false));
  pixels.back() = 0;
  assert(paint.on_paint(pixels.data(), write) && !paint.request(true));
  pixels.back() = 255;
  assert(paint.on_paint(pixels.data(), write) && paint.request(true) && !paint.request(true));
  assert(!paint.observed && copies == 0);
  auto stale = paint;
  assert(!stale.on_paint(pixels.data(), [](const void*) { return false; }) && !stale.observed);
  pixels.back() = 254;
  assert(!stale.on_paint(pixels.data(), write) && !stale.observed && copies == 0);
  pixels.back() = 255;
  assert(paint.on_paint(pixels.data(), write) && paint.observed && copies == 1);
  assert(paint.on_paint(pixels.data(), write) && copies == 1);
  pixels.back() = 253;
  assert(!paint.on_paint(pixels.data(), write) && copies == 1);
  pixels.back() = 255;
  char name[] = "/tmp/taomni-qa-paint-XXXXXX";
  int fd = mkstemp(name);
  assert(fd >= 0);
  pixels.back() = 254;
  assert(!write_view(fd, pixels.data()));
  pixels.back() = 255;
  assert(write_view(fd, pixels.data()));
  assert(lseek(fd, 0, SEEK_END) == static_cast<off_t>(kBytes));
  assert(!write_view(fd, pixels.data()));
  assert(unlink(name) == 0 && ftruncate(fd, 0) == 0);
  assert(!write_view(fd, pixels.data()));
  assert(close(fd) == 0);
}
