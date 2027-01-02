#include "source_navigation.h"
#include <atomic>
#include <cassert>
#include <string>
#include <thread>

int main() {
  using namespace tao_browser;
  assert(SourceDocument("GET", kSourceUrl));
  assert(!SourceDocument("POST", kSourceUrl));
  for (auto url : {"", "about:blank", "https://tao-source.invalid/text?alternate",
                   "https://tao-source.invalid/text#fragment", "https://tao-source.invalid.evil/text"})
    assert(!SourceDocument("GET", url));

  SourceNavigation reader, other;
  assert(!reader.Pending(0) && !reader.Consume(0) && !reader.Consume(7));
  assert(!reader.Bind(7, false) && !reader.Bind(-1, true) && !reader.Bind(0, true));
  assert(reader.Bind(7, true) && reader.Pending(7) && !reader.Served());
  assert(!reader.Bind(7, true) && !reader.Bind(8, true));
  assert(!reader.Pending(8) && !reader.Consume(8) && !other.Consume(7));
  std::atomic<int> delivered = 0;
  auto consume = [&] { if (reader.Consume(7)) ++delivered; };
  std::thread first(consume), second(consume);
  first.join();
  second.join();
  assert(delivered == 1 && reader.Served() && !reader.Pending(7));
  assert(!reader.Consume(7) && !reader.Bind(7, true) && !reader.Bind(8, true));
  assert(!other.Served() && other.Bind(8, true) && other.Consume(8));
}
