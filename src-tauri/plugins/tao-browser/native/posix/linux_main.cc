#include "../windows_renderer.h"
#include <unistd.h>

int RunBrowser(CefMainArgs& args);

int main(int argc, char** argv) {
  if (geteuid() == 0 || getuid() != geteuid() || getgid() != getegid()) return 70;
  CefMainArgs args(argc, argv);
  if (argc == 1) return RunBrowser(args);
  using Renderer = tao_browser::WindowsRenderer;
  const int result = CefExecuteProcess(args, new Renderer(Renderer::Routing::MandatoryRelay), nullptr);
  return result < 0 ? 71 : result;
}
