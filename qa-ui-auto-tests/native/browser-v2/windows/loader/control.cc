// Test a load-time sibling DLL in a network-free Windows AppContainer.
// Only a second copy of this program can be launched. The child verifies
// its expected container identity before it reports a successful load.
#include <windows.h>
#include <sddl.h>
#include <userenv.h>

#include <algorithm>
#include <array>
#include <string>
#include <string_view>
#include <vector>

extern "C" __declspec(dllimport) int TaomniLoaderMarker();

namespace {

constexpr DWORD kSetupError = 0x71000000;
constexpr DWORD kLaunchError = 0x72000000;
constexpr DWORD kTokenError = 0x73000000;

struct Handles {
  PROCESS_INFORMATION info = {};
  HANDLE token = nullptr;
  PSID sid = nullptr;
  LPPROC_THREAD_ATTRIBUTE_LIST attributes = nullptr;
  ~Handles() {
    if (info.hProcess) CloseHandle(info.hProcess);
    if (info.hThread) CloseHandle(info.hThread);
    if (token) CloseHandle(token);
    if (attributes) DeleteProcThreadAttributeList(attributes);
    if (sid) FreeSid(sid);
  }
};

// Both LPAC controls use registryRead. The separate installation comparison
// adds Chromium's named installation capability, never a network capability.
struct NamedCapability {
  PSID* groups = nullptr;
  PSID* ids = nullptr;
  DWORD group_count = 0;
  DWORD id_count = 0;
  bool Fill(const wchar_t* name, SID_AND_ATTRIBUTES& capability) {
    if (!DeriveCapabilitySidsFromName(name, &groups, &group_count,
                                     &ids, &id_count) || id_count != 1) {
      return false;
    }
    capability = {ids[0], SE_GROUP_ENABLED};
    return true;
  }
  ~NamedCapability() {
    for (DWORD i = 0; i < group_count; ++i) LocalFree(groups[i]);
    for (DWORD i = 0; i < id_count; ++i) LocalFree(ids[i]);
    LocalFree(groups);
    LocalFree(ids);
  }
};

DWORD CheckToken(HANDLE token, TOKEN_INFORMATION_CLASS key, bool expected) {
  DWORD value = 0;
  DWORD size = 0;
  const DWORD origin = kTokenError | (static_cast<DWORD>(key) << 16);
  if (!GetTokenInformation(token, key, &value, sizeof(value), &size)) {
    return origin | GetLastError();
  }
  if (size != sizeof(value)) return origin | 0x8000 | size;
  return ((value != 0) == expected) ? 0 : (origin | 0x4000);
}

// Check the effective opt-out on an in-memory descriptor. This assigns no
// permissions to any actual file. Use only the test child's own identity.
bool GrantsRead(HANDLE token, const wchar_t* acl, bool expected) {
  PSECURITY_DESCRIPTOR descriptor = nullptr;
  if (!ConvertStringSecurityDescriptorToSecurityDescriptorW(
          acl, SDDL_REVISION_1, &descriptor, nullptr)) {
    return false;
  }
  GENERIC_MAPPING mapping = {FILE_GENERIC_READ, FILE_GENERIC_WRITE,
                             FILE_GENERIC_EXECUTE, FILE_ALL_ACCESS};
  PRIVILEGE_SET privileges = {};
  DWORD length = sizeof(privileges);
  DWORD granted = 0;
  BOOL accepted = FALSE;
  const BOOL valid = AccessCheck(descriptor, token, FILE_READ_DATA, &mapping,
                                 &privileges, &length, &granted, &accepted);
  LocalFree(descriptor);
  return valid && (accepted != FALSE) == expected &&
         granted == (expected ? FILE_READ_DATA : 0u);
}

DWORD VerifyChild(Handles& handles, bool lpac) {
  if (auto error = CheckToken(handles.token, TokenIsAppContainer, true)) {
    return error;
  }
  alignas(TOKEN_APPCONTAINER_INFORMATION) std::array<BYTE, 512> data{};
  DWORD size = 0;
  if (!GetTokenInformation(handles.token, TokenAppContainerSid, data.data(),
                           static_cast<DWORD>(data.size()), &size)) {
    return kTokenError + 2;
  }
  auto* info = reinterpret_cast<TOKEN_APPCONTAINER_INFORMATION*>(data.data());
  if (!info->TokenAppContainer ||
      !EqualSid(info->TokenAppContainer, handles.sid)) {
    return kTokenError + 3;
  }
  // This Windows build rejects the TokenIsLessPrivilegedAppContainer query
  // with ERROR_INVALID_PARAMETER. Ordinary containers should match ALL
  // APPLICATION PACKAGES. LPAC must opt out of that access.
  HANDLE query = nullptr;
  if (!DuplicateToken(handles.token, SecurityIdentification, &query)) {
    return kTokenError | 0x50000 | GetLastError();
  }
  const bool denied = GrantsRead(query, L"O:SYG:SYD:(A;;0x1;;;WD)", false);
  const bool packages = GrantsRead(query, L"O:SYG:SYD:(A;;0x1;;;WD)(A;;0x1;;;AC)", !lpac);
  CloseHandle(query);
  if (!denied || !packages) return kTokenError + 5;
  return TaomniLoaderMarker() == 158 ? 0 : kTokenError + 4;
}

DWORD Launch(bool child, std::wstring_view mode) {
  const bool install = mode == L"install";
  const bool lpac = install || mode == L"lpac";
  if (!lpac && mode != L"container") return 12;
  BOOL contained = FALSE;
  if (!IsProcessInJob(GetCurrentProcess(), nullptr, &contained) || !contained) {
    return kSetupError + 1;
  }
  wchar_t name[51] = {};
  const DWORD count = GetEnvironmentVariableW(L"TAOMNI_LOADER_TEST", name, 51);
  if (count != 49 || std::wstring_view(name, 9) != L"cr.sb.net" ||
      !std::all_of(name + 9, name + count, [](wchar_t ch) {
        return (ch >= L'0' && ch <= L'9') || (ch >= L'A' && ch <= L'F');
      })) {
    return kSetupError + 2;
  }
  // The attribute list uses caller-owned memory and a live SID.
  std::vector<BYTE> bytes;
  NamedCapability registry;
  NamedCapability installation;
  std::array<SID_AND_ATTRIBUTES, 2> capabilities{};
  Handles handles;
  if (DeriveAppContainerSidFromAppContainerName(name, &handles.sid) != S_OK ||
      !OpenProcessToken(GetCurrentProcess(), child ? TOKEN_QUERY | TOKEN_DUPLICATE : TOKEN_QUERY,
                        &handles.token)) {
    return kSetupError + 3;
  }
  if (child) return VerifyChild(handles, lpac);
  if (auto error = CheckToken(handles.token, TokenIsAppContainer, false)) {
    return error;
  }
  wchar_t image[MAX_PATH] = {};
  const auto length = GetModuleFileNameW(nullptr, image, MAX_PATH);
  if (!length || length >= MAX_PATH ||
      !std::wstring_view(image).ends_with(L"\\taomni_loader_control.exe")) {
    return kSetupError + 5;
  }
  const DWORD attributes = lpac ? 2 : 1;
  SIZE_T size = 0;
  InitializeProcThreadAttributeList(nullptr, attributes, 0, &size);
  if (!size) return kSetupError + 6;
  bytes.resize(size);
  auto* list = reinterpret_cast<LPPROC_THREAD_ATTRIBUTE_LIST>(bytes.data());
  if (!InitializeProcThreadAttributeList(list, attributes, 0, &size)) {
    return kSetupError + 7;
  }
  handles.attributes = list;
  SECURITY_CAPABILITIES caps = {};
  caps.AppContainerSid = handles.sid;
  if (lpac) {
    if (!registry.Fill(L"registryRead", capabilities[0])) return kSetupError + 11;
    if (install && !installation.Fill(L"lpacChromeInstallFiles", capabilities[1])) {
      return kSetupError + 12;
    }
    caps.Capabilities = capabilities.data();
    caps.CapabilityCount = install ? 2 : 1;
  }
  if (!UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
                                 &caps, sizeof(caps), nullptr, nullptr)) {
    return kSetupError + 8;
  }
  DWORD policy = PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT;
  if (lpac && !UpdateProcThreadAttribute(
                  list, 0, PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY,
                  &policy, sizeof(policy), nullptr, nullptr)) {
    return kSetupError + 9;
  }
  STARTUPINFOEXW startup = {};
  startup.StartupInfo.cb = sizeof(startup);
  startup.lpAttributeList = list;
  auto command = std::wstring(L"\"") + image + L"\" " + std::wstring(mode);
  // A deliberately inaccessible test DLL must yield the Windows loader
  // status to the parent, without a modal file-not-found prompt.
  SetErrorMode(GetErrorMode() | SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX);
  if (!CreateProcessW(image, command.data(), nullptr, nullptr, FALSE,
                      EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW, nullptr,
                      nullptr, &startup.StartupInfo, &handles.info)) {
    return kLaunchError | GetLastError();
  }
  DWORD status = 0;
  if (WaitForSingleObject(handles.info.hProcess, 5000) != WAIT_OBJECT_0 ||
      !GetExitCodeProcess(handles.info.hProcess, &status)) {
    return kSetupError + 10;
  }
  return status;
}

}  // namespace

int wmain(int argc, wchar_t** argv) {
  if (argc > 2 || TaomniLoaderMarker() != 158) return 10;
  const bool child = argc == 2;
  wchar_t parent_mode[12] = {};
  if (!child) {
    const auto length = GetEnvironmentVariableW(L"TAOMNI_LOADER_MODE", parent_mode, 12);
    if (length == 0 || length >= 12) return 11;
  }
  const wchar_t* mode = child ? argv[1] : parent_mode;
  return static_cast<int>(Launch(child, mode));
}
