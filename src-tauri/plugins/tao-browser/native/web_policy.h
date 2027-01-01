#pragma once
#include <string>
#include <string_view>

namespace tao_browser {

// Matches taomni_browser_routing::public_web on CEF canonical URLs. The
// supervisor must ALSO admit each final address at the connection boundary.
bool PublicHost(std::string_view host, unsigned port);
bool WebRequest(const std::string& url, const std::string& method, bool navigation);

}  // namespace tao_browser
