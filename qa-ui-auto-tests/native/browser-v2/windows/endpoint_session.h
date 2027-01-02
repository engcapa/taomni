#pragma once
// Drain the selected real-time providers and reject any lost events.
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
