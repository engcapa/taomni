#pragma once

#include "include/cef_parser.h"

#include <array>
#include <string>
#include <string_view>

namespace qa {

// Offline, non-persistent documents. The trusted address field resolves only
// two aliases. Neither IPC nor a document can nominate an arbitrary resource.
class Documents final {
 public:
  Documents() : urls_{Encode("Notebook", "#153953", R"HTML(
    <p>Click inside the note and type. Switch tabs to keep it open.</p>
    <textarea aria-label="Note" maxlength="1024" placeholder="Write a note"></textarea>
    <button onclick="document.querySelector('textarea').value=''">Clear note</button>
  )HTML"
#if defined(_WIN32)
  R"HTML(
    <script>
      // Paint a tiny witness only after trusted input reaches the CEF
      // note. The controller samples the actual returned OSR buffer.
      const note = document.querySelector("textarea");
      note.addEventListener("input", e => {
        if (!e.isTrusted) return;
        const value = note.value;
        document.body.style.boxShadow = value === "x\u4f60\u597d"
            ? "inset 6px 0 #6de4ab" : value === "x" ? "inset 6px 0 #d89645" : "";
      });
    </script>
  )HTML"
#endif
  R"HTML(
  )HTML"), Encode("Reading", "#304334", R"HTML(
    <p>Scroll to explore this offline document.</p>
    <details><summary>About this page</summary>
      This document lives inside the signed application.</details>
    <section>One browser, separate tabs</section>
    <section>Scroll back to the top or return to the notebook.</section>
  )HTML")} {}

  int Page(const std::string& url) const {
    for (size_t i = 0; i < urls_.size(); ++i) {
      if (url == urls_[i]) return static_cast<int>(i) + 1;
    }
    return 0;
  }

  const std::string& Get(int page) const { return urls_[page - 1]; }

 private:
  static std::string Encode(std::string_view title, std::string_view background,
                            std::string_view content) {
    std::string html = R"HTML(<!doctype html><html lang="en"><meta charset="utf-8">
      <meta http-equiv="Content-Security-Policy" content="default-src 'none';
      style-src 'unsafe-inline'; script-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
      <style>html{color:white;font:20px system-ui;background:)HTML";
    html += background;
    html += R"HTML(}body{margin:36px 48px}h1{font-size:34px;margin:12px 0}
      p{line-height:1.5}textarea,button{display:block;box-sizing:border-box;
      padding:12px;border:0;border-radius:6px;font:inherit;color:#143655}
      textarea{width:100%;height:190px;resize:none}button{margin-top:16px;background:#5de1bf}
      section,details{padding:24px;border-top:1px solid #D8DFDA}section{height:390px}
      </style><title>)HTML";
    html += title;
    html += "</title><body><h1>";
    html += title;
    html += "</h1>";
    html += content;
    html += "</body></html>";
    return "data:text/html;base64," + CefBase64Encode(html.data(), html.size()).ToString();
  }

  const std::array<std::string, 2> urls_;
};

}  // namespace qa
