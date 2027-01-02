#pragma once

namespace tao_browser::linux_host {
// Runs in the authenticated, single-threaded browser entry, before CEF.
// The outer process waits for the lifetime of the private PID namespace.
bool Enter(int control, bool diagnostic, bool restricted);
bool ConfigureNetwork(int control, bool relay = false);
#ifdef TAO_LINUX_NAMESPACE_SDK
bool ConfigureServiceResolver();
#endif
bool DropPrivileges();
bool CheckChild(int argc, char** argv);
}  // namespace tao_browser::linux_host
