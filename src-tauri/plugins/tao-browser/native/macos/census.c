// Darwin's proc_info ABI stays within this file. Return a bounded set of
// birth times and role codes, never arguments, content or inherited paths.
#include <arpa/inet.h>
#include <dlfcn.h>
#include <errno.h>
#include <libproc.h>
#include <limits.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/proc_info.h>
#include <sys/sysctl.h>
#include <unistd.h>

typedef int (*SandboxCheck)(pid_t, const char*, int, ...);
struct TaoProcess {
  uint64_t birth;
  int32_t pid;
  uint32_t role;
};

static int role_for(pid_t pid) {
  int query[] = {CTL_KERN, KERN_PROCARGS2, pid};
  size_t size = 256 * 1024;
  char* data = malloc(size);
  if (!data) return 0;
  int role = 0;
  if (sysctl(query, 3, data, &size, NULL, 0) == 0 && size > sizeof(int)) {
    int argc = 0;
    memcpy(&argc, data, sizeof(argc));
    char* p = data + sizeof(int);
    char* end = data + size;
    while (p < end && *p) ++p;
    while (p < end && !*p) ++p;
    const char *type = NULL, *service = NULL, *sandbox = NULL;
    if (argc <= 1 || argc > 1024) goto done;
    for (int i = 0; i < argc; ++i) {
      if (p >= end || !memchr(p, '\0', end - p)) goto done;
      if (strncmp(p, "--type=", 7) == 0) {
        if (type) goto done;
        type = p + 7;
      } else if (strncmp(p, "--utility-sub-type=", 19) == 0) {
        if (service) goto done;
        service = p + 19;
      } else if (strncmp(p, "--service-sandbox-type=", 23) == 0) {
        if (sandbox) goto done;
        sandbox = p + 23;
      }
      if (strncmp(p, "--no-sandbox", 12) == 0 || strncmp(p, "--remote-debugging", 18) == 0 ||
          strncmp(p, "--disable-gpu-sandbox", 21) == 0) goto done;
      p += strlen(p) + 1;
    }
    if (!type) goto done;
    if (!service && !sandbox) {
      if (!strcmp(type, "renderer")) role = 'r';
      if (!strcmp(type, "gpu-process")) role = 'g';
    } else if (service && sandbox && !strcmp(type, "utility")) {
      if (!strcmp(service, "network.mojom.NetworkService") && !strcmp(sandbox, "network")) role = 'n';
      if (!strcmp(service, "storage.mojom.StorageService") && !strcmp(sandbox, "service")) role = 's';
      if (!strcmp(service, "audio.mojom.AudioService") && !strcmp(sandbox, "audio")) role = 'a';
      if (!strcmp(service, "video_capture.mojom.VideoCaptureService") &&
          !strcmp(sandbox, "video_capture")) role = 'v';
    }
  }
done:
  free(data);
  return role;
}

static int endpoints(pid_t pid, int role, uint16_t relay) {
  struct proc_fdinfo entries[4096];
  int size = proc_pidinfo(pid, PROC_PIDLISTFDS, 0, entries, sizeof(entries));
  if (size <= 0 || size >= (int)sizeof(entries) || size % sizeof(entries[0])) return 0;
  for (size_t i = 0; i < (size_t)size / sizeof(entries[0]); ++i) {
    if (entries[i].proc_fdtype != PROX_FDTYPE_SOCKET) continue;
    struct socket_fdinfo info;
    if (proc_pidfdinfo(pid, entries[i].proc_fd, PROC_PIDFDSOCKETINFO, &info, sizeof(info))
        != sizeof(info)) return 0;
    const struct socket_info* s = &info.psi;
    if (s->soi_family != AF_INET && s->soi_family != AF_INET6) continue;
    if (role != 'n' || s->soi_family != AF_INET || s->soi_protocol != IPPROTO_TCP ||
        s->soi_kind != SOCKINFO_TCP) return 0;
    const struct in_sockinfo* connection = &s->soi_proto.pri_tcp.tcpsi_ini;
    if (ntohs((uint16_t)connection->insi_fport) != relay ||
        ntohl(connection->insi_faddr.ina_46.i46a_addr4.s_addr) != INADDR_LOOPBACK) return 0;
  }
  return 1;
}

int tao_mac_sample(int group, const char* app, uint16_t relay, struct TaoProcess* output, int capacity) {
  if (group <= 1 || !app || !output || capacity <= 0 || capacity > 256 || relay < 1024) return -1;
  pid_t pids[257];
  int bytes = proc_listpids(PROC_PGRP_ONLY, group, pids, sizeof(pids));
  if (bytes <= 0 || bytes > (int)(capacity * sizeof(pid_t)) || bytes % sizeof(pid_t)) return -1;
  int count = bytes / sizeof(pid_t);
  SandboxCheck check = (SandboxCheck)dlsym(RTLD_DEFAULT, "sandbox_check");
  if (!check) return -2;
  for (int i = 0; i < count; ++i) {
    int pid = pids[i];
    struct proc_bsdinfo before, after;
    char path[PROC_PIDPATHINFO_MAXSIZE], expected[PROC_PIDPATHINFO_MAXSIZE];
    if (pid <= 1 || proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &before, sizeof(before)) != sizeof(before) ||
        before.pbi_pid != (uint32_t)pid || before.pbi_pgid != (uint32_t)group ||
        before.pbi_ppid != (uint32_t)(pid == group ? getpid() : group) ||
        before.pbi_uid != getuid() || proc_pidpath(pid, path, sizeof(path)) <= 0) return -3;
    int role = pid == group ? 'b' : role_for(pid);
    int n;
    if (role == 'b') {
      n = snprintf(expected, sizeof(expected), "%s/Contents/MacOS/taomni_browser", app);
    } else {
      const char* suffix = role == 'g' ? " (GPU)" : role == 'r' ? " (Renderer)" : "";
      n = snprintf(expected, sizeof(expected),
                   "%s/Contents/Frameworks/taomni_browser Helper%s.app/Contents/MacOS/taomni_browser Helper%s",
                   app, suffix, suffix);
      if (!role || check(pid, NULL, 0) != 1 || check(pid, "file-write-data", 1, app) != 1) return -4;
    }
    if (n <= 0 || n >= (int)sizeof(expected) || strcmp(path, expected)) return -5;
    if (!endpoints(pid, role, relay)) return -6;
    if (proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &after, sizeof(after)) != sizeof(after) ||
        after.pbi_start_tvsec != before.pbi_start_tvsec ||
        after.pbi_start_tvusec != before.pbi_start_tvusec || after.pbi_ppid != before.pbi_ppid ||
        after.pbi_pgid != before.pbi_pgid) return -7;
    output[i] = (struct TaoProcess){
      .birth = before.pbi_start_tvsec * 1000000ull + before.pbi_start_tvusec,
      .pid = pid, .role = (uint32_t)role};
  }
  return count;
}

int tao_mac_retired(const char* app) {
  pid_t pids[32768];
  size_t n = strlen(app);
  int bytes = proc_listpids(PROC_UID_ONLY, getuid(), pids, sizeof(pids));
  if (!n || bytes <= 0 || bytes >= (int)sizeof(pids) || bytes % sizeof(pid_t)) return 0;
  for (size_t i = 0; i < (size_t)bytes / sizeof(pid_t); ++i) {
    char path[PROC_PIDPATHINFO_MAXSIZE];
    if (proc_pidpath(pids[i], path, sizeof(path)) > 0 && !strncmp(path, app, n) && path[n] == '/')
      return 0;
  }
  return 1;
}
