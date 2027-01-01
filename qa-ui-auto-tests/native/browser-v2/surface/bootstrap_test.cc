#include "bootstrap.h"
#include <cstring>
#include <vector>

using tao_browser::Bootstrap;
namespace {
using Words = std::array<uint32_t, 7>;
constexpr Words kDirect{0x334f4154, 3, 15807, 1, 1, 1, 42};
bool Accepted(Words words, std::string endpoint = {}, std::string url = "https://example.org/",
              bool reuse = false, size_t cut = 0) {
  Bootstrap parsed;
  std::vector<uint8_t> data;
  auto push = [&](const void* src, size_t size) {
    auto bytes = reinterpret_cast<const uint8_t*>(src);
    data.insert(data.end(), bytes, bytes + size);
  };
  push(words.data(), sizeof(words));
  for (uint8_t i = 1; i <= 6; ++i) {
    Bootstrap::Id id{};
    id[6] = 64;
    id[8] = 128;
    id[15] = reuse ? 1 : i;
    push(id.data(), id.size());
  }
  for (auto item : {endpoint, std::string("/private/root"), std::string{}, url}) {
    auto len = static_cast<uint32_t>(item.size());
    push(&len, sizeof(len));
    push(item.data(), item.size());
  }
  data.resize(data.size() - cut);
  size_t offset = 0;
  auto read = [&](void* dst, size_t size) {
    if (size > data.size() - offset) return false;
    std::memcpy(dst, data.data() + offset, size);
    offset += size;
    return true;
  };
  return parsed.Decode(read) && parsed.revision == 42 && offset == data.size() &&
      parsed.Identity() == "00000000-0000-4000-8000-000000000004" && !parsed.Decode(read);
}
}  // namespace

int main() {
  if (!Accepted(kDirect) || Accepted(kDirect, "0") ||
      Accepted(kDirect, "", "https://example.org/", true) ||
      Accepted(kDirect, "", "https://example.org/", false, 1)) return 1;
  for (auto index : {0, 1, 2, 3, 4, 5, 6}) {
    Words corrupted = kDirect;
    corrupted[index] = 0xffffffff;
    if (Accepted(corrupted)) return 2;
  }
  Words mode = kDirect;
  mode[3] = 2;
  if (!Accepted(mode, "http://127.0.0.1:8128") || Accepted(mode, "socks5://127.0.0.1:8128")) return 3;
  mode[3] = 3;
  if (!Accepted(mode, "socks5://127.0.0.1:8128") || Accepted(mode, "http://127.0.0.1:8128")) return 4;
  mode[3] = 4;
  if (!Accepted(mode, "8192") || Accepted(mode, "0") || Accepted(mode, "65536")) return 5;
  mode[4] = 2;
  if (!Accepted(mode, "8192")) return 8;
  mode[3] = 1;
  if (Accepted(mode)) return 9;
  mode[3] = 4;
  mode[4] = 1;
  mode[5] = 3;
  if (Accepted(mode, "8192", "")) return 6;
  mode[3] = 1;
  if (Accepted(mode) || !Accepted(mode, "", "")) return 7;
  return 0;
}
