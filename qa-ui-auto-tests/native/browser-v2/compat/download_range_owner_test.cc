#include "download_range_owner.h"
#include <cassert>
#include <memory>

namespace {
struct Client {};
struct RangeClient final : Client {};
struct Request {
  unsigned int id = 0;
  bool read_only = true;
  unsigned int GetIdentifier() const { return id; }
  bool IsReadOnly() const { return read_only; }
};
struct Wrapper {
  std::shared_ptr<Client> client;
  std::shared_ptr<Request> request;
  auto GetClient() const { return client; }
  auto GetRequest() const { return request; }
};
}  // namespace

int main() {
  using tao_browser::OwnsRange;
  auto owner = std::make_shared<RangeClient>();
  auto other = std::make_shared<RangeClient>();
  auto active = std::make_shared<Wrapper>(Wrapper{owner, std::make_shared<Request>()});
  auto callback = std::make_shared<Wrapper>(Wrapper{owner, std::make_shared<Request>()});
  assert(active.get() != callback.get());
  assert(OwnsRange(owner.get(), active, callback));
  active->request->id = 91;
  assert(!OwnsRange(owner.get(), active, callback));
  callback->request->id = 91;
  assert(OwnsRange(owner.get(), active, callback));
  assert(!OwnsRange(other.get(), active, callback));
  callback->client = other;
  assert(!OwnsRange(owner.get(), active, callback));
  callback->client = owner;
  callback->request->read_only = false;
  assert(!OwnsRange(owner.get(), active, callback));
  callback->request.reset();
  assert(!OwnsRange(owner.get(), active, callback));
  callback.reset();
  assert(!OwnsRange(owner.get(), active, callback));
  assert(!OwnsRange(owner.get(), callback, active));
}
