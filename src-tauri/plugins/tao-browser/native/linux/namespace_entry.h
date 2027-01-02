#pragma once

namespace tao_browser::linux_host {
// Available only with the separate namespace SDK. This is never an
// environment variable, URL parameter or command-line-selected policy.
int NamespaceListener();
bool NamespaceZygote();
bool NamespaceService(int argc, char** argv);
}  // namespace tao_browser::linux_host
