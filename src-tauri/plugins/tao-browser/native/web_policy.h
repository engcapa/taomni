#pragma once
#include <string>
#include <string_view>
#include <span>
#include <cstdint>

namespace tao_browser {

// Matches taomni_browser_routing::public_web on CEF canonical URLs. The
// supervisor must ALSO admit each final address at the connection boundary.
bool PublicHost(std::string_view host, unsigned port);
bool WebRequest(const std::string& url, const std::string& method, bool navigation);

// Ordinary signed page engines only. This never authorizes diagnostics,
// standalone probes or the signed origin-pinned fixture.
bool BrowserRequest(const std::string& url, const std::string& method, bool navigation,
                    bool main_frame = true);

// Numeric addresses returned by this context's resolver. Reject the
// entire resolution if any answer is not a browser destination.
bool BrowserAddress(std::string_view address, unsigned port, std::span<const uint16_t> controls);

}  // namespace tao_browser
