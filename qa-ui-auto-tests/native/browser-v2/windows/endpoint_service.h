#pragma once

// Read only the primary token of a process that passed the QA path and
// parent checks. Never open a package, grant capabilities or create a SID
// mapping. The derived name is Chromium's convention, not a signature.
#include <bcrypt.h>
#include <userenv.h>
#pragma comment(lib, "bcrypt.lib")
#pragma comment(lib, "userenv.lib")

namespace endpoint_service {
inline std::wstring Profile(const std::wstring& image) {
  std::array<unsigned char, MAX_PATH * 4> path{};
  if (image.empty() || image.size() >= MAX_PATH) return {};
  const int size = WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, image.data(),
      static_cast<int>(image.size()), reinterpret_cast<char*>(path.data()),
      static_cast<int>(path.size()), nullptr, nullptr);
  std::array<unsigned char, 20> hash{};
  if (size <= 0 || BCryptHash(BCRYPT_SHA1_ALG_HANDLE, nullptr, 0, path.data(),
          static_cast<ULONG>(size), hash.data(), static_cast<ULONG>(hash.size())) != 0) return {};
  constexpr wchar_t digits[] = L"0123456789ABCDEF";
  std::wstring name = L"cr.sb.net";
  for (auto byte : hash) {
    name += digits[byte >> 4];
    name += digits[byte & 15];
  }
  return name;
}

inline bool Matches(HANDLE token, const std::wstring& image) {
  DWORD container = 0, size = 0;
  if (!GetTokenInformation(token, TokenIsAppContainer, &container, sizeof(container), &size) ||
      size != sizeof(container) || container != 1) return false;
  alignas(TOKEN_MANDATORY_LABEL) unsigned char label[sizeof(TOKEN_MANDATORY_LABEL) + SECURITY_MAX_SID_SIZE]{};
  if (!GetTokenInformation(token, TokenIntegrityLevel, label, sizeof(label), &size)) return false;
  const auto integrity = reinterpret_cast<TOKEN_MANDATORY_LABEL*>(label)->Label.Sid;
  if (!integrity || !IsValidSid(integrity) || *GetSidSubAuthorityCount(integrity) != 1 ||
      *GetSidSubAuthority(integrity, 0) > SECURITY_MANDATORY_LOW_RID) return false;
  using Info = TOKEN_APPCONTAINER_INFORMATION;
  alignas(Info) unsigned char bytes[sizeof(Info) + SECURITY_MAX_SID_SIZE]{};
  if (!GetTokenInformation(token, TokenAppContainerSid, bytes, sizeof(bytes), &size)) return false;
  const auto actual = reinterpret_cast<Info*>(bytes)->TokenAppContainer;
  const auto name = Profile(image);
  PSID expected = nullptr;
  if (name.empty() || !actual || !IsValidSid(actual) ||
      FAILED(DeriveAppContainerSidFromAppContainerName(name.c_str(), &expected))) return false;
  const bool matches = EqualSid(expected, actual) != FALSE;
  FreeSid(expected);
  return matches;
}

inline bool Network(HANDLE process, const std::wstring& image) {
  HANDLE token = nullptr;
  if (!OpenProcessToken(process, TOKEN_QUERY, &token)) return false;
  const bool result = Matches(token, image);
  CloseHandle(token);
  return result;
}
}  // namespace endpoint_service
