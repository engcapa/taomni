#include "source_text.h"
#include <algorithm>
#include <cerrno>
#include <cstring>
#include <new>
#include <string_view>
#ifdef _WIN32
#include <windows.h>
#else
#include <iconv.h>
#endif

namespace tao_browser {
void SourceBytes::Discard() {
  for (auto& block : blocks_) {
    if (!block) break;
    block.reset();
    reserved_.fetch_sub(kBlock);
  }
  discarded_ = true;
  size_ = 0;
}

bool SourceBytes::Append(const void* data, size_t size) {
  if (discarded_) return false;
  if (size > kDocument - size_) {
    Discard();
    return false;
  }
  auto* bytes = static_cast<const char*>(data);
  while (size) {
    auto& block = blocks_[size_ / kBlock];
    if (!block) {
      if (reserved_.fetch_add(kBlock) <= kEngine - kBlock) block.reset(new (std::nothrow) char[kBlock]);
      if (!block) {
        reserved_.fetch_sub(kBlock);
        Discard();
        return false;
      }
    }
    auto offset = size_ % kBlock;
    auto count = std::min(size, kBlock - offset);
    std::memcpy(block.get() + offset, bytes, count);
    bytes += count;
    size_ += count;
    size -= count;
  }
  return true;
}

size_t SourceBytes::Pass(const void* input, size_t size, void* output, size_t capacity) {
  auto copied = std::min(size, capacity);
  if (copied) {
    std::memcpy(output, input, copied);
    Append(input, copied);
  }
  return copied;
}

std::string SourceBytes::Read() const {
  std::string out;
  out.reserve(size_);
  for (const auto& block : blocks_) {
    if (!block) break;
    out.append(block.get(), std::min(kBlock, size_ - out.size()));
  }
  return out;
}

namespace {
std::string Lower(std::string text) {
  for (auto& c : text) {
    if (c >= 'A' && c <= 'Z') c += 'a' - 'A';
  }
  return text;
}

// Accept only a bounded, literal HTML meta declaration. Unsupported or
// ambiguous encodings must never be presented as a decoded response.
std::string Meta(const std::string& bytes) {
  auto text = Lower(bytes.substr(0, 1024));
  size_t pos = 0;
  while ((pos = text.find('<', pos)) != std::string::npos) {
    size_t end = text.find(text.compare(pos, 4, "<!--") == 0 ? "-->" : ">", pos);
    if (end == std::string::npos) break;
    if (text.compare(pos, 5, "<meta") == 0 && text.find_first_of(" \t\n\r\f", pos + 5) == pos + 5) {
      auto declaration = text.substr(pos + 5, end - pos - 5);
      auto label = declaration.find("charset");
      if (label != std::string::npos) {
        auto eq = declaration.find_first_not_of(" \r\n\t\f", label + 7);
        if (eq != std::string::npos && declaration[eq] == '=') {
          auto start = declaration.find_first_not_of("'\" \r\n\t\f", eq + 1);
          if (start == std::string::npos) return "invalid";
          return declaration.substr(start, declaration.find_first_of("'\"/; \r\n\t\f", start) - start);
        }
      }
    }
    pos = end + 1;
  }
  return "utf-8";
}

SourceResult Convert(std::string_view input, const std::string& encoding, std::string& output) {
  constexpr size_t limit = SourceBytes::kDocument;
#ifdef _WIN32
  std::wstring wide;
  if (encoding == "UTF-16LE" || encoding == "UTF-16BE") {
    if (input.size() % 2) return SourceResult::Encoding;
    auto* data = reinterpret_cast<const unsigned char*>(input.data());
    const bool be = encoding == "UTF-16BE";
    wide.resize(input.size() / 2);
    for (size_t i = 0; i < wide.size(); ++i) {
      wide[i] = wchar_t(data[i * 2 + be] | (data[i * 2 + !be] << 8));
    }
  } else {
    auto cp = encoding == "GB18030" ? 54936u : encoding == "WINDOWS-1252" ? 1252u : CP_UTF8;
    const int size = static_cast<int>(input.size());
    int count = MultiByteToWideChar(cp, MB_ERR_INVALID_CHARS, input.data(), size, nullptr, 0);
    if (count <= 0) return SourceResult::Encoding;
    wide.resize(count);
    if (MultiByteToWideChar(cp, MB_ERR_INVALID_CHARS, input.data(), size, wide.data(), count) != count)
      return SourceResult::Encoding;
  }
  int length = static_cast<int>(wide.size());
  int count = WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, wide.data(), length, nullptr, 0, nullptr, nullptr);
  if (count <= 0) return SourceResult::Encoding;
  if (static_cast<size_t>(count) > limit) return SourceResult::TooLarge;
  output.resize(count);
  if (WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, wide.data(), length,
                          output.data(), count, nullptr, nullptr) != count) return SourceResult::Encoding;
#else
  auto cd = iconv_open("UTF-8", encoding.c_str());
  if (cd == reinterpret_cast<iconv_t>(-1)) return SourceResult::Encoding;
  size_t remaining = input.size();
  size_t capacity = std::min(limit, remaining * 3);
  output.resize(capacity);
  char* source = const_cast<char*>(input.data());
  char* dest = output.data();
  auto result = iconv(cd, &source, &remaining, &dest, &capacity);
  int error = errno;
  iconv_close(cd);
  if (result == static_cast<size_t>(-1) || remaining || result != 0) {
    output.clear();
    return result == static_cast<size_t>(-1) && error == E2BIG
        ? SourceResult::TooLarge : SourceResult::Encoding;
  }
  output.resize(output.size() - capacity);
#endif
  if (output.find('\0') != std::string::npos) return SourceResult::Encoding;
  return SourceResult::Ok;
}
}  // namespace

SourceResult DecodeSource(std::string bytes, std::string charset, std::string& utf8) {
  utf8.clear();
  if (bytes.size() > SourceBytes::kDocument) return SourceResult::TooLarge;
  std::string_view raw(bytes);
  std::string codec;
  if (raw.starts_with("\xef\xbb\xbf")) {
    raw.remove_prefix(3);
    codec = "UTF-8";
  } else if (raw.starts_with("\xff\xfe") || raw.starts_with("\xfe\xff")) {
    codec = raw.starts_with("\xff\xfe") ? "UTF-16LE" : "UTF-16BE";
    raw.remove_prefix(2);
  } else {
    auto name = charset.empty() ? Meta(bytes) : Lower(std::move(charset));
    if (name == "utf-8" || name == "utf8") codec = "UTF-8";
    else if (name == "gbk" || name == "gb18030" || name == "gb2312") codec = "GB18030";
    else if (name == "iso-8859-1" || name == "windows-1252" || name == "us-ascii") codec = "WINDOWS-1252";
    else if (name == "utf-16le" || name == "utf-16") codec = "UTF-16LE";
    else if (name == "utf-16be") codec = "UTF-16BE";
    else return SourceResult::Encoding;
  }
  if (raw.empty()) return SourceResult::Empty;
  return Convert(raw, codec, utf8);
}

SourceResult FormatSource(const std::string& utf8, bool wrap, bool dark, std::string& html) {
  html.clear();
  if (utf8.empty()) return SourceResult::Empty;
  if (utf8.size() > SourceBytes::kDocument) return SourceResult::TooLarge;
  html = "<!doctype html><meta charset=utf-8><style>html{color-scheme:";
  html += dark ? "dark" : "light dark";
  html += "}body{margin:12px;font:14px/1.6 monospace;counter-reset:line}div{counter-increment:line;"
          "unicode-bidi:isolate;direction:ltr;min-height:1.6em;padding-left:8ch;tab-size:4;white-space:";
  html += wrap ? "pre-wrap;overflow-wrap:anywhere" : "pre";
  html += "}div::before{content:counter(line);user-select:none;float:left;margin-left:-8ch;width:6ch;"
          "opacity:.65;text-align:right}</style><body><div>";
  size_t lines = 1;
  for (size_t i = 0; i < utf8.size(); ++i) {
    switch (utf8[i]) {
      case '\r':
      case '\n':
        if (utf8[i] == '\r' && i + 1 < utf8.size() && utf8[i + 1] == '\n') ++i;
        if (++lines > 100000) {
          html.clear();
          return SourceResult::TooLarge;
        }
        html += "</div><div>";
        break;
      case '<': html += "&lt;"; break;
      case '>': html += "&gt;"; break;
      case '&': html += "&amp;"; break;
      case '\0': html.clear(); return SourceResult::Encoding;
      default: html += utf8[i]; break;
    }
  }
  html += "</div></body>";
  return SourceResult::Ok;
}
}  // namespace tao_browser
