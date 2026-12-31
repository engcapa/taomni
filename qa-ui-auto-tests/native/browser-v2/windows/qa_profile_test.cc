#include "qa_profile.h"

// Native path contract. Neither a CEF runtime nor a certificate is needed.
int main() {
  const std::wstring prefix = L"C:\\Users\\QA User\\AppData\\Local\\Temp\\";
  const std::wstring nonce(32, L'a');
  const auto owner = prefix + L"TaomniCefQA-" + nonce + L"\\com.taomni.app.qa";
  const std::wstring run = L"0123456789abcdef";
  const auto code = owner + L"\\plugins\\tao-browser\\runtime\\0.0.1-qa.1-" +
                    std::wstring(16, L'1') + L"-" + std::wstring(16, L'2');
  const auto executable = code + L"\\taomni_cef_qa.exe";
  if (qa::RunDirectory(executable, run) != owner + L"\\run-" + run) {
    return 1;
  }
  for (const auto& id : {L"", L"1234", L"..\\123456789abcd",
                         L"0123456789abcdef0", L"0123456789ABCDEF"}) {
    if (!qa::RunDirectory(executable, id).empty()) {
      return 2;
    }
  }
  for (const auto& image : {
           executable + L".copy", executable.substr(3), L"\\\\?\\" + executable,
           code + L"\\other.exe", owner + L"\\taomni_cef_qa.exe",
           prefix + L"..\\" + executable.substr(prefix.size() - 5),
           executable.substr(0, prefix.size()) + L"X" + executable.substr(prefix.size() + 1),
       }) {
    if (!qa::RunDirectory(image, run).empty()) {
      return 3;
    }
  }
  for (const auto text : {L"\\com.taomni.app.qa", L"\\plugins", L"\\runtime",
                          L"\\tao-browser", L"0.0.1-qa.1-",
                          L"aaaaaaaaaaaaaaaa", L"1111111111111111", L"2222222222222222"}) {
    auto image = executable;
    const auto offset = image.find(text);
    if (offset != std::wstring::npos) {
      image[offset] = L'X';
      if (!qa::RunDirectory(image, run).empty()) {
        return 4;
      }
    }
  }
  const auto compact = prefix + L"TaomniCefQA-" + nonce + L"\\g-";
  const auto leaf = std::wstring(L"\\taomni_cef_qa.exe");
  if (qa::RunDirectory(compact + L"012345abcdef" + leaf, run) != owner + L"\\run-" + run)
    return 5;
  for (const auto& bad : {L"012345ABCDEF", L"012345abcdef0", L"012345abcde",
                          L"01234\\abcdef", L"012345..cdef"}) {
    if (!qa::RunDirectory(compact + bad + leaf, run).empty()) return 6;
  }
  return 0;
}
