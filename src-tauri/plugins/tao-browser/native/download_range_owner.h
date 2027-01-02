#pragma once

namespace tao_browser {

// CEF constructs a new CToCpp wrapper for CreateURLRequest and each callback.
// GetClient unwraps the original C++ client, which we bind to exactly one
// request. The read-only CefRequest identifier can be zero on both sides.
template <typename Client, typename Request>
bool OwnsRange(const Client* owner, const Request& active, const Request& callback) {
  if (!owner || !active || !callback || active->GetClient().get() != owner ||
      callback->GetClient().get() != owner) return false;
  const auto expected = active->GetRequest();
  const auto actual = callback->GetRequest();
  return expected && actual && expected->IsReadOnly() && actual->IsReadOnly() &&
         expected->GetIdentifier() == actual->GetIdentifier();
}

}  // namespace tao_browser
