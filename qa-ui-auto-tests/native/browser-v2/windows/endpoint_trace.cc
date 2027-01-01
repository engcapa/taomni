// Real-time, scoped ETW counters for Windows CEF qualification. Never save
// packets, DNS names, request contents, or a system-wide ETL. Verify the
// providers using only cache-only DNS and numeric loopback positive controls.
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#define UNICODE
#define _UNICODE
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <windns.h>
#include <evntrace.h>
#include <evntcons.h>
#include <fcntl.h>
#include <io.h>
#include <algorithm>
#include <array>
#include <atomic>
#include <cstdio>
#include <cstring>
#include <filesystem>
#include <mutex>
#include <vector>
#include <tlhelp32.h>
#include <set>
#include <string>
#include <string_view>
#include <thread>
#include "endpoint_udp.h"
#include "endpoint_routes.h"
#include "endpoint_service.h"
#pragma comment(lib, "advapi32.lib")
#pragma comment(lib, "ws2_32.lib")
#pragma comment(lib, "dnsapi.lib")

namespace {
constexpr GUID dns = {0x1c95126e,0x7eea,0x49a9,{0xa3,0xfe,0xa3,0x78,0xb0,0x3d,0xdb,0x4d}};
constexpr GUID sockets = {0xbde46aea,0x2357,0x51fe,{0x73,0x67,0xd5,0x29,0x6f,0x53,0x0b,0xd1}};
constexpr GUID afd = {0xe53c6823,0x7bb8,0x44bb,{0x90,0xdc,0x3f,0x86,0x09,0x0d,0x48,0xa6}};
constexpr GUID net = {0x7dd42a49,0x5329,0x4832,{0x8d,0xfd,0x43,0xd9,0x79,0x15,0x3a,0x88}};
constexpr GUID tcpip = {0x2f07e2ee,0x15db,0x40f1,{0x90,0xef,0x9d,0x7b,0xa2,0x82,0x18,0x8a}};
struct Counts {
  std::atomic_ulong queries{}, udp{}, tcp{}, outside{}, malformed{}, datagrams{}, connects{}, sends{};
  std::atomic_ulong route_checks{}, connected_datagrams{};
  std::atomic_ulong udp_messages{}, tcp_posted{};
  std::atomic_ulong udp_owner_matched{}, udp_owner_conflict{};
  std::atomic_ulong kernel_connects{}, kernel_sends{}, kernel_datagrams{};
  bool kernel = false, transport = false;
  std::set<std::pair<DWORD, uint64_t>> udp_endpoints;
  RouteSockets routes;
  bool control = false;
  std::set<DWORD> emitting;
  std::set<DWORD> route_services;
  unsigned long service_checks = 0;
};

bool CandidatePath(const std::wstring& file, const std::wstring& image, std::wstring_view report) {
  namespace fs = std::filesystem;
  const fs::path path(file);
  if (path.filename() != image) return false;
  auto base = path.parent_path();
  if (image == L"taomni_browser.exe") {
    if (base.filename() != L"g-9276dd95368e") return false;
    base = base.parent_path();
    std::error_code error;
    const auto temp = fs::temp_directory_path(error);
    const auto name = base.filename().wstring();
    constexpr std::wstring_view prefix = L"TaomniCefQA-";
    return !error && fs::equivalent(temp, base.parent_path(), error) &&
           name.starts_with(prefix) && name.size() == prefix.size() + 32 &&
           name.find_first_not_of(L"0123456789abcdef", prefix.size()) == name.npos;
  }
  for (auto segment : {L"0.1.0", L"versions", L"tao-browser", L"plugins",
                       L"com.taomni.app.qa", L"native-appdata"}) {
    if (base.filename() != segment) return false;
    base = base.parent_path();
  }
  if (!base.filename().wstring().starts_with(L"run-")) return false;
  base = base.parent_path();
  const auto name = base.filename().wstring();
  std::error_code error;
  const auto reports = fs::current_path(error) / L"qa-ui-auto-report";
  return !error && base.parent_path() == reports && (report.empty() || name == report) &&
         name.size() > 1 && name[0] == L'w' &&
         name.find_first_not_of(L"0123456789", 1) == name.npos &&
         fs::is_regular_file(path.parent_path() / L".taomni-trust/package.taomni-plugin", error);
}

// Kernel providers do not all honour executable-name filters. Reject
// every event except the observer's own control or a pinned process from
// the disposable QA installation before reading addresses or socket data.
class Selection {
 public:
  void Control() {
    sample.control = true;
    selected_.insert(GetCurrentProcessId());
  }
  void Observe(const std::wstring& name, std::wstring_view report = {}, Selection* parent = nullptr) {
    HANDLE snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS,0);
    if (snapshot == INVALID_HANDLE_VALUE) { ++sample.malformed; return; }
    PROCESSENTRY32W entry{};
    entry.dwSize = sizeof(entry);
    if (Process32FirstW(snapshot,&entry)) do {
      if (entry.szExeFile != name || Accept(entry.th32ProcessID)) continue;
      if (parent && !parent->Accept(entry.th32ParentProcessID) &&
          !Accept(entry.th32ParentProcessID)) continue;
      HANDLE h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE,
                             FALSE,entry.th32ProcessID);
      if (!h) continue;
      wchar_t buffer[512]{};
      DWORD len = 512;
      bool kept = false;
      if (QueryFullProcessImageNameW(h,0,buffer,&len) && WaitForSingleObject(h,0)==WAIT_TIMEOUT) {
        const std::wstring file(buffer,len);
        if (CandidatePath(file, name, report)) {
          const bool service = name == L"taomni_browser.exe" && endpoint_service::Network(h, file);
          std::lock_guard lock(mutex_);
          selected_.insert(entry.th32ProcessID);
          if (service) services_.insert(entry.th32ProcessID);
          handles_.push_back(h);
          kept=true;
        }
      }
      if (!kept) CloseHandle(h);
    } while (Process32NextW(snapshot,&entry));
    CloseHandle(snapshot);
  }
  bool Accept(DWORD pid) {
    std::lock_guard lock(mutex_);
    return selected_.contains(pid);
  }
  size_t Count() const { return selected_.size(); }  // Only after joining both threads.
  size_t Services() const { return services_.size(); }
  bool Service(DWORD pid) {
    std::lock_guard lock(mutex_);
    return services_.contains(pid);
  }
  bool Retired() const {
    return std::all_of(handles_.begin(), handles_.end(), [](HANDLE h) {
      return WaitForSingleObject(h,0) == WAIT_OBJECT_0;
    });
  }
  Counts sample;
  ~Selection() { for (auto h : handles_) CloseHandle(h); }
 private:
  std::mutex mutex_;
  std::set<DWORD> selected_, services_;
  std::vector<HANDLE> handles_;
};

// ProcessTrace invokes this callback serially. Retain only protocol state
// and anonymous counts for the named QA executable, never packet data.
void KernelEvent(PEVENT_RECORD record, Selection& selection) {
  auto& sample = selection.sample;
  // The event can be delivered on a system thread. In the Kernel-Network
  // manifest the first UInt32 names the owner of a TCP/UDP operation.
  const auto id = record->EventHeader.EventDescriptor.Id;
  if (id != 10 && id != 12 && id != 26 && id != 28 && id != 42 && id != 58) return;
  const auto* data = static_cast<const char*>(record->UserData);
  if (!data || record->UserDataLength < sizeof(DWORD)) {
    if (selection.Accept(record->EventHeader.ProcessId)) ++sample.malformed;
    return;
  }
  DWORD owner = 0;
  std::memcpy(&owner, data, sizeof(owner));
  if (!selection.Accept(owner)) return;
  if (id == 42 || id == 58) {
    ++sample.kernel_datagrams;
    ++sample.datagrams;
    return;
  }
  const bool ipv6 = id == 26 || id == 28;
  if (record->UserDataLength < (ipv6 ? 44 : 20)) {
    ++sample.malformed;
    return;
  }
  if (id == 12 || id == 28) ++sample.kernel_connects;
  else ++sample.kernel_sends;
  ++sample.tcp;
  uint32_t peer = 0;
  std::memcpy(&peer, data + 8, sizeof(peer));
  if (ipv6 || peer != htonl(INADDR_LOOPBACK)) ++sample.outside;
}

void WINAPI Record(PEVENT_RECORD record) {
  auto& selection = *static_cast<Selection*>(record->UserContext);
  auto& sample = selection.sample;
  auto& udp_endpoints = sample.udp_endpoints;
  const auto& header = record->EventHeader;
  if (IsEqualGUID(header.ProviderId, net)) return KernelEvent(record, selection);
  const auto id = header.EventDescriptor.Id;
  const bool emitter = selection.Accept(header.ProcessId);
  if (IsEqualGUID(header.ProviderId, tcpip) && id == 1169) {
    const auto owner = endpoint_udp::Owner(record->UserData, record->UserDataLength,
        header.Flags & EVENT_HEADER_FLAG_32_BIT_HEADER ? 4 : 8, header.EventDescriptor.Version);
    if (!owner) {
      if (emitter) ++sample.malformed;
      return;
    }
    const bool owned = selection.Accept(*owner);
    if (!emitter && !owned) return;
    // A conflicting header is evidence to investigate. It cannot clear
    // the strict veto, even if the kernel did not record a datagram.
    ++sample.udp_messages;
    if (owned) ++sample.udp_owner_matched;
    else ++sample.udp_owner_conflict;
    return;
  }
  if (!emitter) return;
  if (IsEqualGUID(header.ProviderId, tcpip)) {
    if (id == 1159) ++sample.tcp_posted;    // TcpSendPosted
    return;
  }
  if (IsEqualGUID(header.ProviderId, dns)) {
    if (id == 3006 || id == 3008) ++sample.queries;
    return;
  }
  if (IsEqualGUID(header.ProviderId, sockets) || IsEqualGUID(header.ProviderId, afd)) {
    const size_t ptr = (header.Flags & EVENT_HEADER_FLAG_32_BIT_HEADER) ? 4 : 8;
    const auto* data = static_cast<const char*>(record->UserData);
    auto size = record->UserDataLength;
    uint64_t endpoint = 0;
    if (id >= 1000 && id <= 1033 && data && size >= 8 + 2*ptr) {
      std::memcpy(&endpoint, data+8+ptr, ptr);
      sample.emitting.insert(header.ProcessId);
      const auto key = std::make_pair(header.ProcessId,endpoint);
      // Cleanup releases the last user handle. The final kernel close
      // can run on a different thread after the process has disappeared.
      if (id == 1001 || id == 1002) {
        sample.routes.Closed(key);
        udp_endpoints.erase(key);
      }
      if (id == 1003 || id == 1005 || id == 1007 || id == 1011 || id == 1013)
        sample.routes.Sent(key);
      if (id == 1003) {
        ++sample.sends;
        if (endpoint && udp_endpoints.contains(key)) {
          ++sample.datagrams;
          ++sample.connected_datagrams;
        }
      }
      if (id == 1005 || id == 1007 || id == 1011 || id == 1013) ++sample.datagrams;
      if (id == 1018 || id == 1021) {
        const size_t address = 20 + ptr*3;
        uint32_t length = 0;
        if (size < address) {++sample.malformed; return;}
        std::memcpy(&length, data + address - 4, 4);
        if (!length) return;
        if (length < 8 || length > size-address) { ++sample.malformed; return; }
        uint16_t family = 0;
        uint32_t peer = 0;
        std::memcpy(&family,data+address,2);
        std::memcpy(&peer,data+address+4,4);
        ++sample.connects;
        uint32_t buffer_length = 0;
        std::memcpy(&buffer_length,data+address-12,sizeof(buffer_length));
        if (sample.control && udp_endpoints.contains(key) && family == AF_INET &&
            peer == htonl(INADDR_LOOPBACK))
          sample.routes.Connected(key, buffer_length != 0);
        if (family != AF_INET || peer != htonl(INADDR_LOOPBACK)) {
          uint16_t port = 0;
          std::memcpy(&port,data+address+2,2);
          // Count Chromium's IPv6 source-address selection independently.
          // It still fails the strict non-loopback check. Never use this
          // address as a destination for a positive control or send probe.
          if (udp_endpoints.contains(key) && RouteSockets::Matches(data + address, length)) {
            ++sample.route_checks;
            sample.routes.Connected(key, buffer_length != 0);
            if (selection.Service(header.ProcessId)) {
              ++sample.service_checks;
              sample.route_services.insert(header.ProcessId);
            }
          }
          std::printf("nonloopback pid=%lu family=%hu port=%hu datagramSocket=%u\n",
            header.ProcessId,family,ntohs(port),udp_endpoints.contains(key) ? 1u : 0u);
          ++sample.outside;
        }
      }
    }
    if (id != 2 && id != 1000) return;
    const size_t offset = id == 2 ? 4 + ptr : 8 + ptr * 2;
    std::array<uint32_t,3> meta{};
    if (!record->UserData || record->UserDataLength < offset+sizeof(meta)) {
      ++sample.malformed;
      return;
    }
    std::memcpy(meta.data(), static_cast<const char*>(record->UserData) + offset, sizeof(meta));
    if (meta[0] != AF_INET && meta[0] != AF_INET6) return;
    if (meta[1] == SOCK_DGRAM || meta[2] == IPPROTO_UDP) {
      ++sample.udp;
      if (endpoint) {
        udp_endpoints.emplace(header.ProcessId,endpoint);
        sample.routes.Created({header.ProcessId,endpoint});
      }
    } else if (endpoint) udp_endpoints.erase({header.ProcessId, endpoint});
    if (meta[1] == SOCK_STREAM || meta[2] == IPPROTO_TCP) ++sample.tcp;
    return;
  }
}

struct Properties {
  EVENT_TRACE_PROPERTIES trace{};
  wchar_t name[128]{};
  wchar_t file[128]{};
};

class Session final {
 public:
  Session(const wchar_t* image, Selection& owner) : selection_(owner), image_(image) {}
  ~Session() { Stop(); }
  ULONG Start() {
    auto& sample = selection_.sample;
    auto& p = props_.trace;
    p.Wnode.BufferSize = sizeof(props_);
    p.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    p.Wnode.ClientContext = 1;
    p.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
    p.FlushTimer = 1;
    p.LoggerNameOffset = offsetof(Properties, name);
    p.LogFileNameOffset = offsetof(Properties, file);
    auto result = StartTraceW(&trace_, name_.c_str(), &p);
    if (result) {
      std::puts("StartTraceW failed");
      return result;
    }
    started_ = true;
    EVENT_TRACE_LOGFILEW input{};
    input.LoggerName = name_.data();
    input.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
    input.EventRecordCallback = Record;
    input.Context = &selection_;
    stream_ = OpenTraceW(&input);
    if (stream_ == INVALID_PROCESSTRACE_HANDLE) {
      result = GetLastError();
      std::puts("OpenTraceW failed");
      return result;
    }
    worker_ = std::thread([this] { status_ = ProcessTrace(&stream_, 1, nullptr, nullptr); });
    EVENT_FILTER_DESCRIPTOR filter{};
    filter.Type = EVENT_FILTER_TYPE_EXECUTABLE_NAME;
    filter.Ptr = reinterpret_cast<ULONGLONG>(image_.c_str());
    filter.Size = static_cast<ULONG>((image_.size()+1) * sizeof(wchar_t));
    ENABLE_TRACE_PARAMETERS params{};
    params.Version = ENABLE_TRACE_PARAMETERS_VERSION_2;
    params.EnableFilterDesc = &filter;
    params.FilterDescCount = 1;
    for (const auto& provider : {dns, sockets, afd, net, tcpip}) {
      result = EnableTraceEx2(trace_, &provider, EVENT_CONTROL_CODE_ENABLE_PROVIDER,
          TRACE_LEVEL_VERBOSE, ~0ull, 0, 3000, &params);
      if (result) {
        std::printf("provider unavailable id=%08lx code=%lu\n", provider.Data1, result);
        if (!IsEqualGUID(provider,net) && !IsEqualGUID(provider,tcpip)) return result;
      } else {
        if (IsEqualGUID(provider,net)) sample.kernel = true;
        if (IsEqualGUID(provider,tcpip)) sample.transport = true;
        std::printf("provider enabled id=%08lx\n", provider.Data1);
      }
    }
    return ERROR_SUCCESS;
  }

  bool Stop() {
    if (!started_) return true;
    started_ = false;
    auto result = ControlTraceW(trace_, nullptr, &props_.trace, EVENT_TRACE_CONTROL_STOP);
    if (result && stream_ != INVALID_PROCESSTRACE_HANDLE) CloseTrace(stream_);
    if (worker_.joinable()) worker_.join();
    if (!result && stream_ != INVALID_PROCESSTRACE_HANDLE) CloseTrace(stream_);
    return !result && !status_ && !props_.trace.EventsLost &&
           !props_.trace.RealTimeBuffersLost && !props_.trace.LogBuffersLost;
  }

 private:
  Selection& selection_;
  Properties props_;
  std::wstring image_;
  std::wstring name_ = L"TaomniCefQa-" + std::to_wstring(GetCurrentProcessId()) +
                       L"-" + std::to_wstring(GetTickCount64()) + L"-" + image_;
  TRACEHANDLE trace_{}, stream_ = INVALID_PROCESSTRACE_HANDLE;
  bool started_ = false;
  ULONG status_{};
  std::thread worker_;
};

bool PositiveControls() {
  DNS_RECORDW* records = nullptr;
  DnsQuery_W(L"taomni-event-control.invalid", DNS_TYPE_A, DNS_QUERY_NO_WIRE_QUERY,
             nullptr, &records, nullptr);
  if (records) DnsRecordListFree(records, DnsFreeRecordList);
  sockaddr_in address{};
  address.sin_family = AF_INET;
  address.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
  int size = sizeof(address);
  auto* peer = reinterpret_cast<sockaddr*>(&address);
  SOCKET server = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
  SOCKET client = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
  SOCKET datagram = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP);
  SOCKET receiver = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP);
  SOCKET quiet = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP);
  bool ok = bind(server, peer, size) == 0 && listen(server, 1) == 0 &&
            getsockname(server, peer, &size) == 0 && connect(client, peer, size) == 0 &&
            send(client, "x", 1, 0) == 1;
  address.sin_port = 0;
  ok = ok && bind(receiver, peer, size) == 0 && getsockname(receiver, peer, &size) == 0 &&
       sendto(datagram, "x", 1, 0, peer, size) == 1 &&
       connect(datagram, peer, size) == 0 && send(datagram, "x", 1, 0) == 1 &&
       connect(quiet, peer, size) == 0;
  sockaddr_in local{};
  ok = ok && getsockname(quiet, reinterpret_cast<sockaddr*>(&local), &size) == 0 &&
       local.sin_addr.s_addr == htonl(INADDR_LOOPBACK);
  for (SOCKET s : {server, client, datagram, receiver, quiet}) closesocket(s);
  return ok;
}

int Report(Selection& selection, bool ok, bool control) {
  const auto& sample = selection.sample;
  for (auto pid : sample.emitting) std::printf("emitter=%lu\n",pid);
  std::printf("datagrams=%lu connects=%lu sends=%lu\n",sample.datagrams.load(),sample.connects.load(),sample.sends.load());
  const bool retired = selection.Retired();
  const bool kernel_traffic = sample.kernel && sample.kernel_connects && sample.kernel_sends;
  std::printf("{\"traceDrained\":%s,\"kernelNetwork\":%s,\"ipv6RouteChecks\":%lu,"
      "\"observedProcesses\":%zu,\"retired\":%s,\"tcpip\":%s,"
      "\"kernelConnects\":%lu,\"kernelSends\":%lu,\"kernelDatagrams\":%lu,"
      "\"otherOutside\":%lu,\"connectedDatagrams\":%lu,"
      "\"tcpPosted\":%lu,\"udpMessages\":%lu,\"datagramEvents\":%lu,"
      "\"udpOwnerMatched\":%lu,\"udpOwnerConflict\":%lu,"
      "\"routeClosedQuiet\":%lu,\"routeClosedSent\":%lu,\"routePending\":%lu,"
      "\"networkServices\":%zu,\"routeServices\":%zu,\"serviceChecks\":%lu,"
      "\"socketConnects\":%lu,\"socketSends\":%lu,"
      "\"tcp\":%lu,\"udp\":%lu,\"dns\":%lu,\"outside\":%lu,\"malformed\":%lu}\n",
      ok ? "true" : "false", sample.kernel ? "true" : "false", sample.route_checks.load(),
      selection.Count(), retired ? "true" : "false", sample.transport ? "true" : "false",
      sample.kernel_connects.load(),sample.kernel_sends.load(),sample.kernel_datagrams.load(),
      sample.outside.load()-sample.route_checks.load(),sample.connected_datagrams.load(),
      sample.tcp_posted.load(), sample.udp_messages.load(),
      sample.datagrams.load(),sample.udp_owner_matched.load(),sample.udp_owner_conflict.load(),
      sample.routes.quiet,sample.routes.sent,sample.routes.Pending(),
      selection.Services(),sample.route_services.size(),sample.service_checks,
      sample.connects.load(),sample.sends.load(),
      sample.tcp.load(),sample.udp.load(),sample.queries.load(),
      sample.outside.load(),sample.malformed.load());
  return (ok && retired && sample.tcp && sample.connects && sample.sends && !sample.outside &&
          !sample.malformed && sample.transport && sample.tcp_posted &&
          (control ? (sample.queries && sample.udp && sample.connected_datagrams &&
                      sample.datagrams > sample.connected_datagrams && sample.udp_owner_matched >= 2 &&
                      !sample.udp_owner_conflict &&
                      sample.routes.quiet == 1 && sample.routes.sent == 1 && !sample.routes.Pending() &&
                      (!sample.kernel || (kernel_traffic && sample.kernel_datagrams >= 2)))
                   : (kernel_traffic && !sample.queries && !sample.datagrams && !sample.udp_messages))) ? 0 : 5;
}

#include "endpoint_operator.h"
}  // namespace

int wmain(int argc, wchar_t** argv) {
  if (argc == 4 && !wcscmp(argv[1], L"--watch")) return Watch(argv[2], argv[3]);
  const bool control = argc == 1;
  const bool cef = argc == 2 && !wcscmp(argv[1], L"--cef");
  const bool host = argc == 2 && !wcscmp(argv[1], L"--host");
  if (!control && !cef && !host) return 2;
  WSADATA data{};
  if (WSAStartup(MAKEWORD(2,2), &data)) return 3;
  const std::wstring image = control ? L"bv2-endpoint-observer.exe" :
                 cef ? L"taomni_browser.exe" : L"taomni-plugin-tao-browser.exe";
  Selection selection;
  if (control) selection.Control();
  Session events(image.c_str(),selection);
  if (auto result = events.Start()) {
    std::printf("ETW unavailable code=%lu\n", result);
    return 4;
  }
  std::jthread watcher;
  if (!control) watcher = std::jthread([&](std::stop_token cancel) {
    while (!cancel.stop_requested()) {
      selection.Observe(image);
      Sleep(15);
    }
  });
  std::puts("ready");
  std::fflush(stdout);
  bool ok = control ? PositiveControls() : std::getchar() == 'Q';
  Sleep(1200);
  ok = events.Stop() && ok;
  if (watcher.joinable()) {watcher.request_stop(); watcher.join();}
  WSACleanup();
  return Report(selection,ok,control);
}
