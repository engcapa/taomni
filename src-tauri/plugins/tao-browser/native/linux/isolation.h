#pragma once

namespace tao_browser::linux_host {
// Runs in the authenticated, single-threaded browser entry, before CEF.
// The outer process waits for the lifetime of the private PID namespace.
bool Enter(int control, bool diagnostic);
bool ConfigureNetwork(int control);
bool DropPrivileges();
bool CheckChild(int argc, char** argv);
}  // namespace tao_browser::linux_host
