#pragma once
// The TCP endpoint owner can be the browser that created the socket. A
// payload PID alone does not identify the caller of connect() or send().
// Keep a separate witness; never reassign or subtract a kernel event.
#include <array>
#include <compare>
#include <cstddef>
#include <cstdint>
#include <map>
#include <vector>

namespace browser_compare::broker {
using Id = std::uint32_t;
using Tick = std::uint64_t;

// Chromium's TransferableSocket closes the original socket immediately
// after WSADuplicateSocketW, even on failure. Never let the client adopt
// the duplicate while the creating process still owns its source handle.
template <typename Socket, typename Duplicate, typename Close, typename Publish>
bool Transfer(Socket& source, Socket invalid, Duplicate duplicate, Close close, Publish publish) {
  if (source == invalid) return false;
  const bool copied = duplicate(source);
  if (!close(source)) return false;  // Caller still owns cleanup.
  source = invalid;
  return copied && publish();
}

struct Process {
  Id parent{};
  Tick birth{}, exit{};
  bool service{};

  bool Includes(Tick when) const { return birth && birth <= when && when < exit; }
};
using Processes = std::map<Id, Process>;

// A site is an exact, single address already recognized by Traffic::Classify.
// Reject wildcard, mapped, unspecified or out-of-fixture addresses.
enum Site { None, Loopback, Origin4, Origin6 };
struct Endpoint {
  Site site{};
  std::uint16_t port{};
  auto operator<=>(const Endpoint&) const = default;
};
struct Path {
  Endpoint local, remote;
  auto operator<=>(const Path&) const = default;
  bool Valid() const {
    return local.site && remote.site && local.port && remote.port &&
           (local.site == Origin6) == (remote.site == Origin6);
  }
};

struct Event {
  Id caller{}, thread{};
  Tick when{};
  std::uint64_t connection{};  // TCPIP Tcb or Kernel-Network connid, never equated.
  Id bytes{};
  Id owner{};                  // Kernel-Network payload only.
};
struct Link {
  Id browser{}, service{};
  auto operator<=>(const Link&) const = default;
};
struct Evidence {
  std::uint64_t local{}, v4{}, v6{}, bytes{};
};
enum Stage : std::size_t {
  Requests, DecodedRequests, KnownPeers, Paths, Posted, DecodedPosts,
  KernelConnects, KernelSends, KernelPaths, OtherCaller, SameTcb,
  SamePath, SameOwner, SameConnection, SameBytes, SameTime, SameThread,
  Linked, Duplicates, Stale, Overflow, PostV0, PostV1, PostV2, PostUnsupported,
  PostTcb, NoConnectionId, OutOfOrder, PostAfterSend, LateSend, StageCount
};

// Microsoft-Windows-TCPIP manifests, TcpRequestConnect (1002) and
// TcpSendPosted (1159). The 26100 manifest retains all three send versions.
// v1 adds SendAvailable and ActivityID, v2 appends congestion counters.
// Tcb (Pointer) and NumBytes (UInt32) are unchanged across versions.
constexpr bool Schema(unsigned id, unsigned version) {
  return (id == 1002 && version == 0) || (id == 1159 && version <= 2);
}
struct Result {
  std::array<std::uint64_t, StageCount> stages{};
  std::map<Link, Evidence> links;
};

class Witness {
 public:
  Result result;

  void Request(Path path, Event event) {
    if (!Reserve()) return;
    ++result.stages[Paths];
    requests_[path].push_back(event);
    ++tcbs_[event.connection];
  }
  void Post(Event event) {
    if (Reserve()) posts_[event.connection].push_back(event);
  }
  void Kernel(Path path, Event event, bool connect) {
    if (!Reserve()) return;
    ++result.stages[KernelPaths];
    (connect ? connects_ : sends_)[path].push_back(event);
  }

  // Use the first write only. No searching for a more convenient size or
  // timestamp after a mismatch. Reject reused TCBs, tuples and ties.
  void Finish(const Processes& processes) {
    auto& stage = result.stages;
    if (stage[Overflow]) return;
    for (const auto& [path, starts] : requests_) {
      const auto& request = starts.front();
      const auto& connects = connects_[path];
      const auto& posts = posts_[request.connection];
      const auto& sends = sends_[path];
      if (starts.size() != 1 || tcbs_[request.connection] != 1 || connects.size() > 1 ||
          Tied(posts) || Tied(sends)) {
        ++stage[Duplicates];
        continue;
      }
      if (!path.Valid() || !request.connection || posts.empty() ||
          posts.front().caller != request.caller) continue;
      ++stage[SameTcb];
      if (connects.empty() || sends.empty()) continue;
      ++stage[SamePath];
      const auto& connect = connects.front();
      const auto& post = posts.front();
      const auto& send = sends.front();
      auto service = processes.find(request.caller);
      auto browser = processes.find(send.owner);
      if (service == processes.end() || browser == processes.end() ||
          !service->second.service || browser->second.service ||
          service->second.parent != browser->first || connect.owner != send.owner ||
          browser->second.birth >= service->second.birth) continue;
      ++stage[SameOwner];
      if (!connect.connection || !send.connection) {
        ++stage[NoConnectionId];
        continue;
      }
      if (connect.connection != send.connection) continue;
      ++stage[SameConnection];
      if (!post.bytes || post.bytes != send.bytes) continue;
      ++stage[SameBytes];
      if (request.when > connect.when || connect.when > post.when) {
        ++stage[OutOfOrder];
        continue;
      }
      if (post.when > send.when) { ++stage[PostAfterSend]; continue; }
      if (send.when - post.when > 100000) {  // 10 ms in FILETIME.
        ++stage[LateSend];
        continue;
      }
      ++stage[SameTime];
      if (!post.thread || post.thread != send.thread || send.caller != post.caller) continue;
      ++stage[SameThread];
      if (!service->second.Includes(request.when) || !service->second.Includes(send.when) ||
          !browser->second.Includes(request.when) || !browser->second.Includes(send.when)) {
        ++stage[Stale];
        continue;
      }
      auto& proof = result.links[{send.owner, request.caller}];
      ++stage[Linked];
      if (path.remote.site == Loopback) ++proof.local;
      else if (path.remote.site == Origin4) ++proof.v4;
      else ++proof.v6;
      proof.bytes += send.bytes;
    }
  }

 private:
  bool Reserve() {
    if (events_ < 16384) { ++events_; return true; }
    ++result.stages[Overflow];
    return false;
  }
  static bool Tied(const std::vector<Event>& events) {
    for (std::size_t i = 1; i < events.size(); ++i) if (events[i].when <= events[0].when) return true;
    return false;
  }

  std::size_t events_ = 0;
  std::map<Path, std::vector<Event>> requests_, connects_, sends_;
  std::map<std::uint64_t, std::vector<Event>> posts_;
  std::map<std::uint64_t, std::size_t> tcbs_;
};
}  // namespace browser_compare::broker
