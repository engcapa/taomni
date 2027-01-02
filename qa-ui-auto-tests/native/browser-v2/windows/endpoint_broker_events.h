// Included in Traffic. Read fields by manifest name and exact width, using
// stack buffers only. Missing fields never establish broker attribution.
static broker::Site SiteOf(const unsigned char* ip, bool v6) {
  // Classify has exactly one address per accepted TCP class. The local
  // port of an outbound socket is ephemeral, not an origin service port.
  switch (Classify(ip, 38573, v6, false)) {
    case LocalTcp: return broker::Loopback;
    case OriginTcp: return broker::Origin4;
    case OriginTcp6: return broker::Origin6;
    default: return broker::None;
  }
}

static bool Address(PEVENT_RECORD event, bool remote, broker::Endpoint& out) {
  unsigned char bytes[sizeof(sockaddr_in6)]{};
  DWORD length = 0;
  if (!Property(event, remote ? L"RemoteAddressLength" : L"LocalAddressLength",
                &length, sizeof(length)) ||
      (length != sizeof(sockaddr_in) && length != sizeof(sockaddr_in6)) ||
      !Property(event, remote ? L"RemoteAddress" : L"LocalAddress", bytes, length))
    return false;
  const bool v6 = length == sizeof(sockaddr_in6);
  USHORT family = 0, port = 0;
  std::memcpy(&family, bytes, sizeof(family));
  std::memcpy(&port, bytes + 2, sizeof(port));
  if (family != (v6 ? AF_INET6 : AF_INET)) return false;
  if (v6) {
    DWORD scope = 0;
    std::memcpy(&scope, bytes + 24, sizeof(scope));
    if (scope) return false;
  }
  const auto* ip = bytes + (v6 ? 8 : 4);
  out = {SiteOf(ip, v6), ntohs(port)};
  if (remote && Classify(ip, out.port, v6, false) == Unknown) out.site = broker::None;
  return true;
}

static broker::Event Caller(PEVENT_RECORD event) {
  auto& h = event->EventHeader;
  return {h.ProcessId, h.ThreadId, static_cast<uint64_t>(h.TimeStamp.QuadPart)};
}

// Microsoft-Windows-TCPIP TcpRequestConnect and TcpSendPosted. The caller
// was independently selected as an AppContainer network service.
void ServiceEvent(PEVENT_RECORD event, unsigned id) {
  auto& stage = witness.result.stages;
  ++stage[id == 1002 ? broker::Requests : broker::Posted];
  auto call = Caller(event);
  const unsigned version = event->EventHeader.EventDescriptor.Version;
  if (id == 1159) {
    const auto field = version == 0 ? broker::PostV0 : version == 1 ? broker::PostV1 :
                       version == 2 ? broker::PostV2 : broker::PostUnsupported;
    ++stage[field];
  }
  if (!broker::Schema(id, version) ||
      !Property(event, L"Tcb", &call.connection,
                event->EventHeader.Flags & EVENT_HEADER_FLAG_32_BIT_HEADER ? 4 : 8) ||
      !call.connection) return;
  if (id == 1159) {
    ++stage[broker::PostTcb];
    if (!Property(event, L"NumBytes", &call.bytes, sizeof(call.bytes)) || !call.bytes) return;
    ++stage[broker::DecodedPosts];
    witness.Post(call);
    return;
  }
  broker::Path path;
  if (!Address(event, true, path.remote)) return;
  ++stage[broker::DecodedRequests];
  if (!path.remote.site) return;
  ++stage[broker::KnownPeers];
  if (Address(event, false, path.local) && path.Valid()) witness.Request(path, call);
}

void KernelTcp(PEVENT_RECORD event, DWORD owner, bool connect, bool v6,
               const unsigned char* ip, uint16_t port, uint32_t size) {
  auto& stage = witness.result.stages;
  ++stage[connect ? broker::KernelConnects : broker::KernelSends];
  auto call = Caller(event);
  if (!connect && call.caller != owner) ++stage[broker::OtherCaller];
  call.owner = owner;
  call.bytes = size;
  unsigned char local[16]{};
  uint16_t source = 0;
  if (!Property(event, L"saddr", local, v6 ? 16 : 4) ||
      !Property(event, L"sport", &source, sizeof(source))) return;
  broker::Path path{{SiteOf(local, v6), ntohs(source)}, {SiteOf(ip, v6), port}};
  if (!path.Valid() || (!Property(event, L"connid", &call.connection, 4) &&
                       !Property(event, L"connid", &call.connection, 8))) return;
  witness.Kernel(path, call, connect);
}
