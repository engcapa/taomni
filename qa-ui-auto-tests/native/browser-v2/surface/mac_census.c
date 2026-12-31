// Read-only observations of processes in one disposable CEF process group.
// Build this into the external macOS QA controller, never the application.
#include <dlfcn.h>
#include <libproc.h>
#include <stdint.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

typedef int (*SandboxCheck)(pid_t, const char*, int, ...);

// Keep the Darwin proc_info ABI inside this translation unit.
struct Sample {
  uint64_t birth_us;
  int sandbox;
  int write_denied;
  int sockets;
  int internet;
};

int sample_qa_process(pid_t group, pid_t pid, const char* executable,
                      const char* sentinel, struct Sample* result) {
  struct proc_bsdinfo before, after;
  char path[PROC_PIDPATHINFO_MAXSIZE];
  if (group <= 1 || pid <= 1 ||
      proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &before, sizeof(before)) != sizeof(before) ||
      before.pbi_pid != (uint32_t)pid || before.pbi_pgid != (uint32_t)group ||
      before.pbi_ppid != (uint32_t)(pid == group ? getpid() : group) ||
      before.pbi_uid != getuid() || proc_pidpath(pid, path, sizeof(path)) <= 0 ||
      strcmp(path, executable) != 0) return 1;

  // QA-only Seatbelt query. A missing interface is a failure. The path
  // filter checks permission without opening the controller's sentinel.
  SandboxCheck check = (SandboxCheck)dlsym(RTLD_DEFAULT, "sandbox_check");
  if (!check) return 2;
  result->sandbox = check(pid, NULL, 0);
  result->write_denied = check(pid, "file-write-data", 1, sentinel);
  result->birth_us = before.pbi_start_tvsec * 1000000 + before.pbi_start_tvusec;
  result->sockets = result->internet = 0;

  struct proc_fdinfo fds[4096];
  int size = proc_pidinfo(pid, PROC_PIDLISTFDS, 0, fds, sizeof(fds));
  if (size <= 0 || size >= (int)sizeof(fds) || size % sizeof(fds[0])) return 3;
  for (size_t i = 0; i < size / sizeof(fds[0]); ++i) {
    if (fds[i].proc_fdtype != PROX_FDTYPE_SOCKET) continue;
    struct socket_fdinfo info;
    if (proc_pidfdinfo(pid, fds[i].proc_fd, PROC_PIDFDSOCKETINFO, &info, sizeof(info))
        != sizeof(info)) return 4;
    result->sockets++;
    if (info.psi.soi_family == AF_INET || info.psi.soi_family == AF_INET6)
      result->internet++;
  }
  if (proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &after, sizeof(after)) != sizeof(after) ||
      after.pbi_start_tvsec != before.pbi_start_tvsec ||
      after.pbi_start_tvusec != before.pbi_start_tvusec ||
      after.pbi_ppid != before.pbi_ppid || after.pbi_pgid != before.pbi_pgid) return 5;
  return 0;
}
