// Real-time, scoped ETW counters for Windows CEF qualification. Never save
// packets, DNS names, request contents, or a system-wide ETL. Verify the
// providers using only cache-only DNS and numeric loopback positive controls.
#define WIN32_LEAN_AND_MEAN
#define UNICODE
#define _UNICODE
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <windns.h>
#include <evntrace.h>
#include <evntcons.h>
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
  bool kernel = false;
} sample;

bool CandidatePath(const std::wstring& file, const std::wstring& image) {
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
  return !error && base.parent_path() == reports && name.size() > 1 && name[0] == L'w' &&
         name.find_first_not_of(L"0123456789", 1) == name.npos &&
         fs::is_regular_file(path.parent_path() / L".taomni-trust/package.taomni-plugin", error);
}

// Kernel providers do not all honour executable-name filters. Reject
// every event except the observer's own control or a pinned process from
// the disposable QA installation, before touching any provider payload.
class Selection {
 public:
  void Control() { selected_.insert(GetCurrentProcessId()); }
  void Observe(const std::wstring& name) {
    HANDLE snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS,0);
    if (snapshot == INVALID_HANDLE_VALUE) { ++sample.malformed; return; }
    PROCESSENTRY32W entry{};
    entry.dwSize = sizeof(entry);
    if (Process32FirstW(snapshot,&entry)) do {
      if (entry.szExeFile != name || Accept(entry.th32ProcessID)) continue;
      HANDLE h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE,
                             FALSE,entry.th32ProcessID);
      if (!h) continue;
      wchar_t buffer[512]{};
      DWORD len = 512;
      bool kept = false;
      if (QueryFullProcessImageNameW(h,0,buffer,&len) && WaitForSingleObject(h,0)==WAIT_TIMEOUT) {
        const std::wstring file(buffer,len);
        if (CandidatePath(file, name)) {
          std::lock_guard lock(mutex_);
          selected_.insert(entry.th32ProcessID);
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
  ~Selection() { for (auto h : handles_) CloseHandle(h); }
 private:
  std::mutex mutex_;
  std::set<DWORD> selected_;
  std::vector<HANDLE> handles_;
} selection;

// ProcessTrace invokes this callback serially. Retain only protocol state
// and anonymous counts for the named QA executable, never packet data.
std::set<std::pair<DWORD, uint64_t>> udp_endpoints;
std::set<DWORD> emitting;
void WINAPI Record(PEVENT_RECORD record) {
  const auto& header = record->EventHeader;
  if (!selection.Accept(header.ProcessId)) return;
  const auto id = header.EventDescriptor.Id;
  if (IsEqualGUID(header.ProviderId, tcpip)) {
    if (id == 1169) ++sample.udp_messages;  // UdpEndpointSendMessages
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
      emitting.insert(header.ProcessId);
      const auto key = std::make_pair(header.ProcessId,endpoint);
      if (id == 1001) udp_endpoints.erase(key);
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
        if (family != AF_INET || peer != htonl(INADDR_LOOPBACK)) {
          uint16_t port = 0;
          std::memcpy(&port,data+address+2,2);
          // Count Chromium's IPv6 source-address selection independently.
          // It still fails the strict non-loopback check. Never use this
          // address as a destination for a positive control or send probe.
          constexpr unsigned char probe[16] = {0x20,1,0x48,0x60,0x48,0x60,0,0,0,0,0,0,0,0,0x88,0x88};
          if (udp_endpoints.contains(key) && family == AF_INET6 && ntohs(port) == 443 &&
              length >= sizeof(sockaddr_in6) &&
              !std::memcmp(data + address + offsetof(sockaddr_in6, sin6_addr),probe,sizeof(probe))) {
            ++sample.route_checks;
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
      if (endpoint) udp_endpoints.emplace(header.ProcessId,endpoint);
    } else if (endpoint) udp_endpoints.erase({header.ProcessId, endpoint});
    if (meta[1] == SOCK_STREAM || meta[2] == IPPROTO_TCP) ++sample.tcp;
    return;
  }
  if (!IsEqualGUID(header.ProviderId, net)) return;
  if (id == 42 || id == 58) {
    ++sample.datagrams;
    return;
  }
  if (id != 10 && id != 12 && id != 26 && id != 28) return;
  ++sample.tcp;
  if (!record->UserData || record->UserDataLength < 20) {
    ++sample.malformed;
    return;
  }
  uint32_t peer = 0;
  std::memcpy(&peer, static_cast<const char*>(record->UserData) + 8, sizeof(peer));
  if (id >= 26 || peer != htonl(INADDR_LOOPBACK)) ++sample.outside;
}

struct Properties {
  EVENT_TRACE_PROPERTIES trace{};
  wchar_t name[128]{};
  wchar_t file[128]{};
};

class Session final {
 public:
  explicit Session(const wchar_t* image) : image_(image) {}
  ~Session() { Stop(); }
  ULONG Start() {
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
  Properties props_;
  std::wstring image_;
  std::wstring name_ = L"TaomniCefQa-" + std::to_wstring(GetCurrentProcessId()) +
                       L"-" + std::to_wstring(GetTickCount64());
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
  bool ok = bind(server, peer, size) == 0 && listen(server, 1) == 0 &&
            getsockname(server, peer, &size) == 0 && connect(client, peer, size) == 0 &&
            send(client, "x", 1, 0) == 1;
  address.sin_port = 0;
  ok = ok && bind(receiver, peer, size) == 0 && getsockname(receiver, peer, &size) == 0 &&
       sendto(datagram, "x", 1, 0, peer, size) == 1 &&
       connect(datagram, peer, size) == 0 && send(datagram, "x", 1, 0) == 1;
  for (SOCKET s : {server, client, datagram, receiver}) closesocket(s);
  return ok;
}
}  // namespace

int wmain(int argc, wchar_t** argv) {
  const bool control = argc == 1;
  const bool cef = argc == 2 && !wcscmp(argv[1], L"--cef");
  const bool host = argc == 2 && !wcscmp(argv[1], L"--host");
  if (!control && !cef && !host) return 2;
  WSADATA data{};
  if (WSAStartup(MAKEWORD(2,2), &data)) return 3;
  const std::wstring image = control ? L"bv2-endpoint-observer.exe" :
                 cef ? L"taomni_browser.exe" : L"taomni-plugin-tao-browser.exe";
  if (control) selection.Control();
  Session events(image.c_str());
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
  for (auto pid : emitting) std::printf("emitter=%lu\n",pid);
  std::printf("datagrams=%lu connects=%lu sends=%lu\n",sample.datagrams.load(),sample.connects.load(),sample.sends.load());
  std::printf("{\"traceDrained\":%s,\"kernelNetwork\":%s,\"ipv6RouteChecks\":%lu,"
      "\"tcpPosted\":%lu,\"udpMessages\":%lu,\"datagramEvents\":%lu,"
      "\"tcp\":%lu,\"udp\":%lu,\"dns\":%lu,\"outside\":%lu,\"malformed\":%lu}\n",
      ok ? "true" : "false", sample.kernel ? "true" : "false", sample.route_checks.load(),
      sample.tcp_posted.load(), sample.udp_messages.load(),
      sample.datagrams.load(), sample.tcp.load(),sample.udp.load(),sample.queries.load(),
      sample.outside.load(),sample.malformed.load());
  return (ok && sample.tcp && sample.connects && sample.sends && !sample.outside && !sample.malformed &&
          (control ? (sample.queries && sample.udp && sample.connected_datagrams &&
                      sample.datagrams > sample.connected_datagrams)
                   : (sample.kernel && !sample.queries && !sample.datagrams && !sample.udp_messages))) ? 0 : 5;
}
