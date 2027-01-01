// Included only by endpoint_trace.cc. The optionally elevated observer
// receives a numeric report ID, never a program to launch or a file to write.
// One local pipe carries these commands and anonymous counter summaries.
#pragma once

class OperatorPipe final {
 public:
  ~OperatorPipe() { if (control_ != INVALID_HANDLE_VALUE) CloseHandle(control_); }

  bool Open(std::wstring_view nonce, std::wstring_view caller) {
    if (nonce.size() != 32 || nonce.find_first_not_of(L"0123456789abcdef") != nonce.npos ||
        caller.empty() || caller.size() > 10 || caller.find_first_not_of(L"0123456789") != caller.npos)
      return false;
    const std::wstring name = L"\\\\.\\pipe\\TaomniCefQa-" + std::wstring(nonce);
    // Deny impersonation of the reader even by a local pipe server.
    control_ = CreateFileW(name.c_str(),GENERIC_READ|GENERIC_WRITE,0,nullptr,OPEN_EXISTING,
                           SECURITY_SQOS_PRESENT|SECURITY_ANONYMOUS, nullptr);
    ULONG pid = 0;
    if (control_ == INVALID_HANDLE_VALUE || !GetNamedPipeServerProcessId(control_, &pid) ||
        !pid || std::to_wstring(pid) != caller) return false;
    HANDLE out = INVALID_HANDLE_VALUE;
    if (!DuplicateHandle(GetCurrentProcess(),control_,GetCurrentProcess(),&out,
                         0,FALSE,DUPLICATE_SAME_ACCESS)) return false;
    const int fd = _open_osfhandle(reinterpret_cast<intptr_t>(out),_O_WRONLY | _O_BINARY);
    if (fd < 0) { CloseHandle(out); return false; }
    const int result = _dup2(fd, _fileno(stdout));
    _close(fd);
    return result == 0 && setvbuf(stdout,nullptr,_IONBF,0) == 0;
  }

  // Four little-endian bytes. A report ID starts observation, zero stops
  // it. A closed pipe, partial message or expiry can never yield a pass.
  bool Receive(DWORD& value) const {
    while (GetTickCount64() < deadline_) {
      DWORD available = 0, read = 0;
      if (!PeekNamedPipe(control_,nullptr,0,nullptr,&available,nullptr)) return false;
      if (available >= sizeof(value))
        return ReadFile(control_, &value,sizeof(value),&read,nullptr) && read == sizeof(value);
      Sleep(50);
    }
    return false;
  }
 private:
  HANDLE control_ = INVALID_HANDLE_VALUE;
  const ULONGLONG deadline_ = GetTickCount64() + 15 * 60 * 1000;
};

int ObservedRun(const OperatorPipe& pipe, DWORD number) {
  const auto folder = L"w" + std::to_wstring(number);
  Selection module, engine;
  const std::wstring host = L"taomni-plugin-tao-browser.exe", cef = L"taomni_browser.exe";
  Session host_session(host.c_str(),module), cef_session(cef.c_str(),engine);
  if (host_session.Start() || cef_session.Start()) return 4;
  std::jthread watcher([&](std::stop_token cancel) {
    while (!cancel.stop_requested()) {
      module.Observe(host,folder);
      engine.Observe(cef,folder,&module);
      Sleep(12);
    }
  });
  std::printf("ready %lu\n",number);
  DWORD end = 1;
  const bool finished = pipe.Receive(end) && end == 0;
  Sleep(1200);
  const bool host_ok = host_session.Stop();
  const bool cef_ok = cef_session.Stop();
  watcher.request_stop();
  watcher.join();
  std::puts("module");
  int first = Report(module,finished && host_ok,false);
  std::puts("engine");
  int second = Report(engine,finished && cef_ok,false);
  std::printf("completed %lu %d %d\n",number,first,second);
  return finished ? std::max(first,second) : 4;
}

int Watch(std::wstring_view nonce, std::wstring_view caller) {
  OperatorPipe pipe;
  if (!pipe.Open(nonce,caller)) return 2;
  WSADATA data{};
  if (WSAStartup(MAKEWORD(2,2), &data)) return 3;
  Selection observer;
  observer.Control();
  Session session(L"bv2-endpoint-observer.exe",observer);
  if (session.Start()) return 4;
  const bool sent = PositiveControls();
  Sleep(1200);
  const int control = Report(observer,session.Stop() && sent,true);
  std::printf("control %d\n",control);
  if (control) return 4;
  int result = 0;
  for (DWORD runs = 0; runs < 8; ++runs) {
    DWORD number = 0;
    if (!pipe.Receive(number) || number > 9999) return 4;
    if (number == 0) break;
    const int code = ObservedRun(pipe,number);
    if (code == 4) return code;
    result = std::max(result,code);
  }
  WSACleanup();
  return result;
}
