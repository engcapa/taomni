// Portable tests for the fail-closed cross-provider join. No ETW privileges.
#include "endpoint_broker.h"
#include <cassert>

namespace {
using namespace browser_compare::broker;
void Handoff() {
  for (char failure : {'-', 'd', 'c', 'p', 'i'}) {
    int source = failure == 'i' ? -1 : 75;
    int stage = 0;
    const bool ok = Transfer(source, -1,
        [&](int handle) {
          assert(stage == 0 && handle == 75);
          stage = 1;
          return failure != 'd';
        },
        [&](int handle) {
          assert(stage == 1 && handle == 75);
          stage = 2;
          return failure != 'c';
        },
        [&] {
          assert(stage == 2 && source == -1);
          stage = 3;
          return failure != 'p';
        });
    assert(ok == (failure == '-'));
    assert(source == (failure == 'c' ? 75 : -1));
    assert(stage == (failure == 'i' ? 0 : failure == 'd' || failure == 'c' ? 2 : 3));
  }
}

struct Sample {
  Processes processes{{81, {0, 5, 300000, false}}, {82, {81, 8, 200000, true}}};
  Path request_path{{Loopback, 52543}, {Loopback, 54321}};
  Path connect_path = request_path, send_path = request_path;
  Event request{82, 118, 10, 777};
  Event connect{4, 987, 12, 123, 0, 81};
  Event post{82, 119, 20, 777, 155};
  Event send{82, 119, 21, 123, 155, 81};

  Result Run(char duplicate = 0, char skip = 0) const {
    Witness witness;
    if (skip != 'r') witness.Request(request_path, request);
    if (skip != 'c') witness.Kernel(connect_path, connect, true);
    if (skip != 'p') witness.Post(post);
    if (skip != 's') witness.Kernel(send_path, send, false);
    if (duplicate == 'r') witness.Request(request_path, request);
    if (duplicate == 'c') witness.Kernel(connect_path, connect, true);
    if (duplicate == 'p') witness.Post(post);
    if (duplicate == 's') witness.Kernel(send_path, send, false);
    if (duplicate == 't') witness.Request({{Loopback, 52544}, {Loopback, 54321}}, request);
    if (duplicate == 'x') for (int i = 0; i < 16384; ++i) witness.Post({});
    witness.Finish(processes);
    return witness.result;
  }
};
template <typename Change>
void Deny(Change change) {
  Sample sample;
  change(sample);
  const auto result = sample.Run();
  assert(result.links.empty() && !result.stages[Linked]);
}
}  // namespace

int main() {
  Handoff();
  static_assert(Schema(1002, 0) && !Schema(1002, 1));
  static_assert(Schema(1159, 0) && Schema(1159, 1) && Schema(1159, 2));
  static_assert(!Schema(1159, 3) && !Schema(1159, 255) && !Schema(1160, 0));
  const auto proof = Sample{}.Run();
  assert(proof.links.size() == 1 && proof.stages[Linked] == 1);
  const auto& row = proof.links.at({81, 82});
  assert(row.bytes == 155 && row.local == 1 && !row.v4 && !row.v6);
  for (auto site : {Origin4, Origin6}) {
    Sample dual;
    dual.send_path = dual.connect_path = dual.request_path = {{site, 52543}, {site, 38573}};
    const auto hit = dual.Run().links.at({81, 82});
    assert(!hit.local && hit.v4 == (site == Origin4) && hit.v6 == (site == Origin6));
  }
  for (char operation : {'r', 'c', 'p', 's'}) {
    assert(Sample{}.Run(operation).links.empty());
    assert(Sample{}.Run(0, operation).links.empty());
  }
  assert(Sample{}.Run('t').links.empty());
  assert(Sample{}.Run('x').links.empty());
  Deny([](Sample& x) { x.processes.erase(82); });
  Deny([](Sample& x) { x.processes.erase(81); });
  Deny([](Sample& x) { x.processes[82].service = false; });
  Deny([](Sample& x) { x.processes[81].service = true; });
  Deny([](Sample& x) { x.processes[82].parent = 83; });
  Deny([](Sample& x) { x.processes[82].birth = 11; });
  Deny([](Sample& x) { x.processes[81].birth = 8; });
  Deny([](Sample& x) { x.processes[82].exit = 21; });
  Deny([](Sample& x) { x.processes[81].exit = 21; });
  Deny([](Sample& x) { x.connect.owner = 82; });
  Deny([](Sample& x) { x.send.owner = 82; });
  Deny([](Sample& x) { x.send.thread = 118; });
  Deny([](Sample& x) { x.send.caller = 81; });
  Deny([](Sample& x) { x.post.caller = 81; });
  Deny([](Sample& x) { x.request.caller = 81; });
  Deny([](Sample& x) { x.send.bytes = 154; });
  Deny([](Sample& x) { x.send.bytes = x.post.bytes = 0; });
  Deny([](Sample& x) { x.request.connection = 778; });
  Deny([](Sample& x) { x.connect.connection = 124; });
  Deny([](Sample& x) { x.send.connection = x.connect.connection = 0; });
  Deny([](Sample& x) { x.post.connection = x.request.connection = 0; });
  Deny([](Sample& x) { x.request_path.local.port++; });
  Deny([](Sample& x) { x.send_path.remote.port++; });
  Deny([](Sample& x) { x.send_path.local.site = Origin4; });
  Deny([](Sample& x) { x.connect_path.remote.site = Origin6; });
  Deny([](Sample& x) { x.request.when = 13; });
  Deny([](Sample& x) { x.connect.when = 21; });
  Deny([](Sample& x) { x.send.when = 19; });
  Deny([](Sample& x) { x.send.when = 100021; });
}
