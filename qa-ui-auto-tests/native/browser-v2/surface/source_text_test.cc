#include "source_text.h"
#include <algorithm>
#include <array>
#include <string>

using namespace tao_browser;

int main() {
  std::string utf8, html;
  std::string sample = "\xef\xbb\xbf<pre>\xe4\xbd\xa0\xe5\xa5\xbd</pre>\r\n<script>&amp;";
  {
    SourceBytes body;
    std::string forwarded;
    for (size_t i = 0; i < sample.size();) {
      char out[2];
      auto n = body.Pass(sample.data() + i, sample.size() - i, out, sizeof(out));
      if (n == 0) return 1;
      forwarded.append(out, n);
      i += n;
    }
    if (body.Read() != sample || forwarded != sample) return 2;
    if (DecodeSource(body.Read(), "GBK", utf8) != SourceResult::Ok || utf8 != sample.substr(3)) return 3;
    if (FormatSource(utf8, true, false, html) != SourceResult::Ok ||
        html.find("<script>") != std::string::npos ||
        html.find("</div><div>&lt;script&gt;&amp;amp;") == std::string::npos) return 4;
  }
  const std::string meta = "<meta charset='gb2312'>";
  if (DecodeSource(meta + "\xc4\xe3\xba\xc3", "", utf8) != SourceResult::Ok ||
      utf8 != meta + "\xe4\xbd\xa0\xe5\xa5\xbd") return 5;
  if (DecodeSource("\x81", "utf-8", utf8) != SourceResult::Encoding ||
      DecodeSource("bad", "unknown", utf8) != SourceResult::Encoding ||
      DecodeSource("", "", utf8) != SourceResult::Empty ||
      DecodeSource("\xff\xfe\x60\x4f", "", utf8) != SourceResult::Ok || utf8 != "\xe4\xbd\xa0") return 6;
  if (FormatSource(std::string(100001, '\n'), false, true, html) != SourceResult::TooLarge ||
      !html.empty()) return 7;
  {
    std::array<SourceBytes, 5> docs;
    std::string big(SourceBytes::kDocument, 'a');
    for (size_t i = 0; i < 4; ++i) {
      if (!docs[i].Append(big.data(), big.size()) || !docs[i].Available()) return 8;
    }
    if (SourceBytes::Reserved() != SourceBytes::kEngine) return 9;
    char out = 0;
    if (docs[4].Pass("b", 1, &out, 1) != 1 || out != 'b' || docs[4].Available()) return 10;
    if (docs[0].Pass("z", 1, &out, 1) != 1 || out != 'z' || docs[0].Available() ||
        !docs[0].Read().empty() || SourceBytes::Reserved() != 3 * SourceBytes::kDocument) return 11;
    if (docs[0].Pass("x", 1, &out, 1) != 1 || out != 'x' || !docs[0].Read().empty()) return 12;
  }
  if (SourceBytes::Reserved() != 0) return 13;
  return 0;
}
