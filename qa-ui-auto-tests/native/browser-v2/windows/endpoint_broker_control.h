// A separate hosted positive control. Exercise the actual Winsock broker
// boundary with this same image, one inherited pipe and one byte exchanged
// on numeric IPv4 loopback. No app, profile, DNS or external destination.
struct BrokerControl {
  WSAPROTOCOL_INFOW info{};
  USHORT port{};
};

bool BrokerChild() {
  BrokerControl message{};
  DWORD count = 0;
  if (!ReadFile(GetStdHandle(STD_INPUT_HANDLE), &message, sizeof(message), &count, nullptr) ||
      count != sizeof(message) || ntohs(message.port) < 1024 ||
      message.info.iAddressFamily != AF_INET || message.info.iSocketType != SOCK_STREAM ||
      message.info.iProtocol != IPPROTO_TCP) return false;
  SOCKET client = WSASocketW(FROM_PROTOCOL_INFO, FROM_PROTOCOL_INFO, FROM_PROTOCOL_INFO,
                            &message.info, 0, WSA_FLAG_OVERLAPPED);
  if (client == INVALID_SOCKET) return false;
  sockaddr_in address{};
  address.sin_family = AF_INET;
  address.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
  address.sin_port = message.port;
  const bool ok = connect(client, reinterpret_cast<sockaddr*>(&address), sizeof(address)) == 0 &&
                  send(client, "x", 1, 0) == 1;
  closesocket(client);
  return ok;
}

bool BrokerLaunch(HANDLE reader, PROCESS_INFORMATION& child) {
  wchar_t file[1024]{};
  const auto length = GetModuleFileNameW(nullptr, file, 1024);
  if (!length || length >= 1024) return false;
  std::wstring command = L"\"" + std::wstring(file, length) + L"\" --broker-client";
  SIZE_T bytes = 0;
  InitializeProcThreadAttributeList(nullptr, 1, 0, &bytes);
  if (!bytes || bytes > 65536) return false;
  std::vector<unsigned char> buffer(bytes);
  STARTUPINFOEXW startup{};
  startup.StartupInfo.cb = sizeof(startup);
  startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
  startup.StartupInfo.hStdInput = reader;
  startup.lpAttributeList = reinterpret_cast<LPPROC_THREAD_ATTRIBUTE_LIST>(buffer.data());
  if (!InitializeProcThreadAttributeList(startup.lpAttributeList, 1, 0, &bytes)) return false;
  const bool ok = UpdateProcThreadAttribute(startup.lpAttributeList, 0,
      PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &reader, sizeof(reader), nullptr, nullptr) &&
      CreateProcessW(file, command.data(), nullptr, nullptr, TRUE,
          EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW, nullptr, nullptr,
          &startup.StartupInfo, &child);
  DeleteProcThreadAttributeList(startup.lpAttributeList);
  return ok;
}

bool BrokerExchange(Selection& selection, SOCKET server, SOCKET& client) {
  sockaddr_in address{};
  address.sin_family = AF_INET;
  address.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
  int length = sizeof(address);
  auto* peer = reinterpret_cast<sockaddr*>(&address);
  if (bind(server, peer, length) || listen(server, 1) || getsockname(server, peer, &length) ||
      ntohs(address.sin_port) < 1024) return false;
  HANDLE reader = nullptr, writer = nullptr;
  SECURITY_ATTRIBUTES attributes{sizeof(attributes), nullptr, TRUE};
  if (!CreatePipe(&reader, &writer, &attributes, sizeof(BrokerControl))) return false;
  PROCESS_INFORMATION child{};
  const bool launched = BrokerLaunch(reader, child);
  CloseHandle(reader);
  if (!launched) { CloseHandle(writer); return false; }
  CloseHandle(child.hThread);
  selection.BrokerChildProcess(child);  // Takes ownership of the child handle.
  BrokerControl message{};
  message.port = address.sin_port;
  DWORD count = 0;
  const bool handed = browser_compare::broker::Transfer(client, INVALID_SOCKET,
      [&](SOCKET source) { return WSADuplicateSocketW(source, child.dwProcessId, &message.info) == 0; },
      [](SOCKET source) { return closesocket(source) == 0; },
      [&] { return WriteFile(writer, &message, sizeof(message), &count, nullptr) &&
                   count == sizeof(message); });
  // Unblock the client on every failure, including a failed duplicate or
  // close. Exiting the child also disposes of an unconsumed duplicate.
  CloseHandle(writer);
  if (WaitForSingleObject(child.hProcess, 5000) != WAIT_OBJECT_0) {
    TerminateProcess(child.hProcess, 7);
    WaitForSingleObject(child.hProcess, 1000);
    return false;
  }
  DWORD code = 1;
  u_long nonblocking = 1;
  if (!handed || !GetExitCodeProcess(child.hProcess, &code) || code ||
      ioctlsocket(server, FIONBIO, &nonblocking)) return false;
  SOCKET connection = accept(server, nullptr, nullptr);
  if (connection == INVALID_SOCKET) return false;
  char data = 0;
  const bool received = recv(connection, &data, 1, 0) == 1 && data == 'x';
  closesocket(connection);
  return received;
}

bool BrokerProbe(Selection& selection) {
  SOCKET server = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
  SOCKET client = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
  const bool ok = server != INVALID_SOCKET && client != INVALID_SOCKET &&
                  BrokerExchange(selection, server, client);
  if (server != INVALID_SOCKET) closesocket(server);
  if (client != INVALID_SOCKET) closesocket(client);
  return ok;
}
