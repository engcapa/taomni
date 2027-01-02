// A TAP is the only route out of one private network namespace. No host
// address is opened until Rust has admitted the corresponding guest frame.
#define _GNU_SOURCE
#include <errno.h>
#include <limits.h>
#include <poll.h>
#include <pthread.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <libslirp.h>

enum { MAX_FDS = 4096, MAX_TIMERS = 8 };
typedef int (*inspect_fn)(void*, const unsigned char*, size_t, int);
typedef struct {
  SlirpTimerCb run;
  void* arg;
  int64_t expires;
} Timer;

typedef struct {
  Slirp* stack;
  int tap, count, failed;
  struct pollfd fds[MAX_FDS];
  Timer timers[MAX_TIMERS];
  void* owner;
  inspect_fn inspect;
} Link;

// libslirp may cache resolver state globally. Serialize library calls, not
// blocking polls, across the instance-local links of simultaneous identities.
static pthread_mutex_t library = PTHREAD_MUTEX_INITIALIZER;
static int64_t now_ns(void* unused) {
  (void)unused;
  struct timespec ts;
  if (clock_gettime(CLOCK_MONOTONIC, &ts)) abort();
  return (int64_t)ts.tv_sec * 1000000000 + ts.tv_nsec;
}

static void* create_timer(SlirpTimerCb run, void* arg, void* opaque) {
  Link* link = opaque;
  for (size_t i = 0; i < MAX_TIMERS; ++i) {
    if (!link->timers[i].run) {
      link->timers[i] = (Timer){run, arg, INT64_MAX};
      return &link->timers[i];
    }
  }
  link->failed = 1;
  return NULL;
}
static void release_timer(void* timer, void* unused) {
  (void)unused;
  if (timer) ((Timer*)timer)->run = NULL;
}
static void schedule(void* timer, int64_t when, void* unused) {
  (void)unused;
  if (timer) ((Timer*)timer)->expires = when;
}
static void failure(const char* message, void* opaque) {
  (void)message;
  ((Link*)opaque)->failed = 1;
}
static void noop(void* unused) { (void)unused; }
static void handle(int fd, void* unused) { (void)fd; (void)unused; }

static ssize_t receive(const void* packet, size_t length, void* opaque) {
  Link* link = opaque;
  if (!link->inspect(link->owner, packet, length, 1)) return (ssize_t)length;
  ssize_t sent;
  do {
    sent = write(link->tap, packet, length);
  } while (sent < 0 && errno == EINTR);
  if (sent != (ssize_t)length) link->failed = 1;
  return sent;
}

static int add(int fd, int events, void* opaque) {
  Link* link = opaque;
  if (fd < 0 || link->count >= MAX_FDS) {
    link->failed = 1;
    return -1;
  }
  int i = link->count++;
  link->fds[i] = (struct pollfd){
      .fd = fd, .events = (events & SLIRP_POLL_IN ? POLLIN : 0) |
                          (events & SLIRP_POLL_OUT ? POLLOUT : 0) |
                          (events & SLIRP_POLL_PRI ? POLLPRI : 0)};
  return i;
}

static int ready(int i, void* opaque) {
  Link* link = opaque;
  if (i < 1 || i >= link->count || link->fds[i].revents & POLLNVAL) {
    link->failed = 1;
    return SLIRP_POLL_ERR;
  }
  int state = link->fds[i].revents;
  return (state & POLLIN ? SLIRP_POLL_IN : 0) | (state & POLLOUT ? SLIRP_POLL_OUT : 0) |
         (state & POLLPRI ? SLIRP_POLL_PRI : 0) | (state & POLLHUP ? SLIRP_POLL_HUP : 0) |
         (state & POLLERR ? SLIRP_POLL_ERR : 0);
}

// New libslirp uses socket callbacks from configuration v6. Keep the
// reviewed v4 layout for distributions still shipping libslirp 4.7.
#if SLIRP_CONFIG_VERSION_MAX >= 6
enum { CONFIG_VERSION = 6 };
#else
enum { CONFIG_VERSION = 4 };
#endif

static const SlirpCb callbacks = {
    .send_packet = receive, .guest_error = failure, .clock_get_ns = now_ns,
    .timer_new = create_timer, .timer_free = release_timer, .timer_mod = schedule,
#if SLIRP_CONFIG_VERSION_MAX >= 6
    .register_poll_socket = handle, .unregister_poll_socket = handle,
#else
    .register_poll_fd = handle, .unregister_poll_fd = handle,
#endif
    .notify = noop};

static Slirp* create(Link* link, int loopback) {
  SlirpConfig config = {
      .version = CONFIG_VERSION, .in_enabled = true, .in6_enabled = true, .vprefix_len = 64,
      .if_mru = 1500, .if_mtu = 1500, .disable_dhcp = true, .enable_emu = false,
      .disable_host_loopback = !loopback};
  if (inet_pton(AF_INET, "10.0.2.0", &config.vnetwork) != 1 ||
      inet_pton(AF_INET, "255.255.255.0", &config.vnetmask) != 1 ||
      inet_pton(AF_INET, "10.0.2.2", &config.vhost) != 1 ||
      inet_pton(AF_INET, "10.0.2.3", &config.vnameserver) != 1 ||
      inet_pton(AF_INET, "10.0.2.15", &config.vdhcp_start) != 1 ||
      inet_pton(AF_INET6, "fd00::", &config.vprefix_addr6) != 1 ||
      inet_pton(AF_INET6, "fd00::2", &config.vhost6) != 1 ||
      inet_pton(AF_INET6, "fd00::3", &config.vnameserver6) != 1) return NULL;
  return slirp_new(&config, &callbacks, link);
}

static int tick(Link* link) {
  uint32_t timeout = 16;
  link->count = 1;
  link->fds[0] = (struct pollfd){.fd = link->tap, .events = POLLIN};
  pthread_mutex_lock(&library);
#if SLIRP_CONFIG_VERSION_MAX >= 6
  slirp_pollfds_fill_socket(link->stack, &timeout, add, link);
#else
  slirp_pollfds_fill(link->stack, &timeout, add, link);
#endif
  pthread_mutex_unlock(&library);
  if (link->failed) return -1;
  int size = poll(link->fds, link->count, (int)timeout);
  if (size < 0 && errno != EINTR) return -1;
  if (link->fds[0].revents & (POLLHUP | POLLERR | POLLNVAL)) return -1;
  pthread_mutex_lock(&library);
  slirp_pollfds_poll(link->stack, size < 0, ready, link);
  for (int i = 0; i < MAX_TIMERS && !link->failed; ++i) {
    Timer* t = &link->timers[i];
    if (t->run && t->expires <= now_ns(NULL) / 1000000) {
      t->expires = INT64_MAX;
      t->run(t->arg);
    }
  }
  pthread_mutex_unlock(&library);
  if (size > 0 && (link->fds[0].revents & POLLIN)) {
    for (int i = 0; i < 64 && !link->failed; ++i) {
      unsigned char packet[65536];
      ssize_t n = read(link->tap, packet, sizeof(packet));
      if (n < 0 && (errno == EINTR || errno == EAGAIN)) break;
      if (n <= 0 || n > 1514) return -1;
      if (link->inspect(link->owner, packet, (size_t)n, 0)) {
        pthread_mutex_lock(&library);
        slirp_input(link->stack, packet, (int)n);
        pthread_mutex_unlock(&library);
      }
    }
  }
  return link->failed ? -1 : 0;
}

int tao_run_gateway(int tap, int loopback, void* owner, inspect_fn inspect) {
  if (tap < 0 || !owner || !inspect) return -1;
  Link link = {.tap = tap, .owner = owner, .inspect = inspect};
  pthread_mutex_lock(&library);
  link.stack = create(&link, loopback);
  pthread_mutex_unlock(&library);
  if (!link.stack) return -1;
  while (!link.failed && inspect(owner, NULL, 0, 2)) {
    if (tick(&link)) link.failed = 1;
  }
  pthread_mutex_lock(&library);
  slirp_cleanup(link.stack);
  pthread_mutex_unlock(&library);
  return link.failed ? -1 : 0;
}
