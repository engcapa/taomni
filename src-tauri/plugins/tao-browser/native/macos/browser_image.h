#pragma once

#include <stdio.h>
#include <string.h>
#include <strings.h>
#include <sys/stat.h>
#include <unistd.h>

// Only call on an exact path already matched against the selected tree.
// Preserve the staging ownership, mode and single-link invariants while live.
static inline int tao_single_image(const char* path) {
  struct stat st;
  return lstat(path, &st) == 0 && S_ISREG(st.st_mode) && st.st_uid == getuid() &&
         st.st_nlink == 1 && (st.st_mode & 07777) == 0500;
}

// One byte-for-byte predicate at admission and for each subsequent sample.
// Aliases and near matches remain failures. Report only a fixed category,
// never a raw path. Do not open an untrusted observed path to classify it.
static inline int tao_browser_image(const char* app, const char* path) {
  if (!app || !path || app[0] != '/') return -5;
  char expected[PROC_PIDPATHINFO_MAXSIZE];
  static const char entry[] = "/Contents/MacOS/taomni_browser";
  static const char volume[] = "/System/Volumes/Data";
  const int n = snprintf(expected, sizeof(expected), "%s%s", app, entry);
  if (n <= 0 || n >= (int)sizeof(expected)) return -40;
  if (!strcmp(path, expected)) return 1;
  if (!strcasecmp(path, expected)) return -41;
  if (!strncmp(path, volume, sizeof(volume) - 1) &&
      !strcmp(path + sizeof(volume) - 1, expected)) return -42;
  const size_t len = strlen(path), prefix = strlen(app);
  if (len >= sizeof(entry) - 1 && !strcmp(path + len - (sizeof(entry) - 1), entry)) {
    // This shape alone never establishes who made the copy.
    if (strstr(path, ".code_sign_clone/code_sign_clone.") &&
        strstr(path, "/taomni_browser.app.bundle/Contents/MacOS/")) return -47;
    return -43;
  }
  if (len > prefix && path[prefix] == '/' && !memcmp(path, app, prefix)) return -44;
  return -21;
}
