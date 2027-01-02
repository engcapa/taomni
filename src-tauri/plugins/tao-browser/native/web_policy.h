#pragma once
#include <string>
#include <string_view>

namespace tao_browser {

// Matches taomni_browser_routing::public_web on CEF canonical URLs. The
// supervisor must ALSO admit each final address at the connection boundary.
bool PublicHost(std::string_view host, unsigned port);
bool WebRequest(const std::string& url, const std::string& method, bool navigation);

// Ordinary signed page engines only. This never authorizes diagnostics,
// standalone probes or the signed origin-pinned fixture.
bool BrowserRequest(const std::string& url, const std::string& method, bool navigation,
                    bool main_frame = true);

}  // namespace tao_browser
