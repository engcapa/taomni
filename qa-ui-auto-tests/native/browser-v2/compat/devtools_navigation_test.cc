// Exercise the production UI -> IO handoff without loading CEF or binding a debugger.
#include "devtools_navigation.h"
#include <atomic>
#include <cassert>
#include <string>
#include <thread>

using tao_browser::DevToolsDocument;
using tao_browser::DevToolsNavigation;

namespace {
constexpr auto prefix = "devtools://devtools/bundled/devtools_app.html?";
constexpr auto base = "remoteBase=https://chrome-devtools-frontend.appspot.com/serve_file/@";
const std::string revision = "0123456789abcdef0123456789abcdef01234567";
const std::string query = base + revision + "/&targetType=tab";
const std::string url = prefix + query;

void Document() {
  assert(DevToolsDocument(url));
  assert(DevToolsDocument(url + "&can_dock=true"));
  assert(DevToolsDocument(url + "&panel=elements"));
  assert(DevToolsDocument(url + "&can_dock=true&panel=elements"));
  assert(DevToolsDocument(std::string(prefix) + base + std::string(40, '0') + "/&targetType=tab"));
  for (const auto& rejected : {
      "devtools://devtools.evil/bundled/devtools_app.html?" + query,
      "devtools://devtools:8888/bundled/devtools_app.html?" + query,
      "devtools://user@devtools/bundled/devtools_app.html?" + query,
      "devtools://devtools/remote/devtools_app.html?" + query,
      "devtools://devtools/bundled/../devtools_app.html?" + query,
      "devtools://devtools/bundled/worker_app.html?" + query,
      "devtools://devtools/bundled/app.js?" + query,
      "chrome://devtools/bundled/devtools_app.html?" + query,
      "https://devtools/bundled/devtools_app.html?" + query,
      std::string(prefix) + "remoteBase=https://example.org/&targetType=tab",
      std::string(prefix) + base + std::string(39, 'f') + "/&targetType=tab",
      std::string(prefix) + base + std::string(40, 'g') + "/&targetType=tab",
      url + "&ws=127.0.0.1:9222", url + "&browserConnection=true",
      url + "&remoteFrontend=true", url + "&disableSelfXssWarnings=true",
      url + "&panel=console", url + "&panel=elements&ws=other",
      url + "&can_dock=true&ws=other", url + "#fragment", url + "%00"}) {
    assert(!DevToolsDocument(rejected));
  }
}

void BoundToLaunch() {
  DevToolsNavigation pending, another_context;
  auto consume = [&] { return pending.Consume(url, "null", "GET"); };
  assert(!consume());
  assert(!pending.Begin({}));
  assert(!pending.Begin([] { return false; }));
  auto current = [] { return true; };
  auto permit = pending.Begin(current);
  assert(permit);
  assert(!another_context.Consume(url, "null", "GET"));
  assert(!pending.Consume(url, "", "GET"));
  assert(!pending.Consume(url, "https://example.org", "GET"));
  assert(!pending.Consume(url, "devtools://devtools", "GET"));
  assert(!pending.Consume(url, "null", "POST"));
  assert(!pending.Consume(url + "&remoteFrontend=true", "null", "GET"));
  assert(consume() && !consume());

  auto cancelled = pending.Begin(current);
  cancelled.reset();
  assert(!consume());
  bool active = true;
  auto stale = pending.Begin([&] { return active; });
  active = false;
  assert(!consume());
  active = true;
  assert(!consume());
  auto first = pending.Begin(current);
  auto second = pending.Begin(current);
  first.reset();
  assert(consume() && !consume());
}

void SingleUse() {
  DevToolsNavigation pending;
  auto permit = pending.Begin([] { return true; });
  std::atomic<int> accepted = 0;
  auto attempt = [&] {
    if (pending.Consume(url, "null", "GET")) ++accepted;
  };
  std::thread first(attempt), second(attempt);
  first.join();
  second.join();
  assert(accepted.load() == 1);
}
}  // namespace

int main() {
  Document();
  BoundToLaunch();
  SingleUse();
}
