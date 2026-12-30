// A test-only observer for a private Weston 14.0.2 instance. Never loaded by CEF.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>
#include <libweston/libweston.h>
#include <libweston/version.h>

#if WESTON_VERSION_MAJOR != 14 || WESTON_VERSION_MINOR != 0 || WESTON_VERSION_MICRO != 2
#error "Use the isolated Weston 14.0.2 test image"
#endif

enum { width = 800, height = 500, bytes = width * height * 4 };
static const char observer_path[] = "/run/observer";
static struct wl_event_source *timer;
static int monitor = -1;
static unsigned int sequence;

static void discard(void) {
    if (timer)
        wl_event_source_remove(timer);
    timer = NULL;
    if (monitor != -1)
        close(monitor);
    monitor = -1;
}

static int capture(struct weston_surface *surface) {
    // Only a bounded, known test buffer may leave the disposable compositor.
    int fd = memfd_create("bv2-frame", MFD_ALLOW_SEALING | MFD_CLOEXEC);
    if (fd == -1)
        return -1;
    if (ftruncate(fd, bytes) == -1)
        goto fail;
    void *data = mmap(NULL, bytes, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    if (data == MAP_FAILED)
        goto fail;
    int result = weston_surface_copy_content(surface, data, bytes, 0, 0, width, height);
    if (munmap(data, bytes) != 0 || result != 0)
        goto fail;
    if (fcntl(fd, F_ADD_SEALS, F_SEAL_SEAL | F_SEAL_WRITE | F_SEAL_GROW | F_SEAL_SHRINK) != 0)
        goto fail;
    return fd;
fail:
    close(fd);
    return -1;
}

static int send_record(struct weston_surface *surface, unsigned int roots, int main) {
    struct wl_client *client = wl_resource_get_client(surface->resource);
    int fds[2] = {-1, -1};
    socklen_t length = sizeof(fds[0]);
    if (getsockopt(wl_client_get_fd(client), SOL_SOCKET, SO_PEERPIDFD, &fds[0], &length) != 0)
        return -1;
    int w = 0, h = 0;
    weston_surface_get_content_size(surface, &w, &h);
    if (roots == 1 && w == width && h == height)
        fds[1] = capture(surface);
    uint32_t row[] = {1, sequence, roots, main, wl_resource_get_id(surface->resource),
                      surface->width, surface->height, w, h, surface->output_mask};
    size_t n = sizeof(int) * (fds[1] < 0 ? 1 : 2);
    struct iovec body = {row, sizeof(row)};
    union {
        uint8_t bytes[CMSG_SPACE(sizeof(fds))];
        struct cmsghdr align;
    } control = {0};
    struct msghdr msg = {
        .msg_iov = &body, .msg_iovlen = 1,
        .msg_control = control.bytes, .msg_controllen = CMSG_SPACE(n)
    };
    struct cmsghdr *hdr = CMSG_FIRSTHDR(&msg);
    hdr->cmsg_level = SOL_SOCKET;
    hdr->cmsg_type = SCM_RIGHTS;
    hdr->cmsg_len = CMSG_LEN(n);
    memcpy(CMSG_DATA(hdr), fds, n);
    ssize_t sent = sendmsg(monitor, &msg, MSG_NOSIGNAL | MSG_DONTWAIT);
    close(fds[0]);
    if (fds[1] >= 0)
        close(fds[1]);
    return sent == sizeof(row) ? 0 : -1;
}

static bool is_top(struct weston_surface *surface) {
    if (!surface || !surface->resource || !weston_surface_is_mapped(surface))
        return false;
    const char *role = weston_surface_get_role(surface);
    return role && !strcmp(role, "xdg_toplevel");
}

static int sample(void *data) {
    struct weston_compositor *compositor = data;
    struct weston_view *view;
    unsigned int roots = 0, mapped = 0;
    ++sequence;
    wl_list_for_each(view, &compositor->view_list, link) {
        if (weston_view_is_mapped(view) && is_top(view->surface))
            ++roots;
    }
    wl_list_for_each(view, &compositor->view_list, link) {
        struct weston_surface *surface = view->surface;
        if (!weston_view_is_mapped(view) || !surface || !surface->resource)
            continue;
        struct weston_surface *top = weston_surface_get_main_surface(surface);
        if (!is_top(top))
            continue;
        if (++mapped > 12 || send_record(surface, roots, surface == top) != 0) {
            discard();
            return 0;
        }
    }
    if (sequence > 1850 || wl_event_source_timer_update(timer, 100) != 0)
        discard();
    return 0;
}

WL_EXPORT int wet_module_init(struct weston_compositor *compositor, int *argc, char *argv[]) {
    (void)argc;
    (void)argv;
    struct sockaddr_un address = {.sun_family = AF_UNIX};
    memcpy(address.sun_path, observer_path, sizeof(observer_path));
    monitor = socket(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC, 0);
    if (monitor == -1)
        return -1;
    if (connect(monitor, (struct sockaddr *)&address, sizeof(address)) != 0)
        goto fail;
    timer = wl_event_loop_add_timer(wl_display_get_event_loop(compositor->wl_display),
                                    sample, compositor);
    if (!timer || wl_event_source_timer_update(timer, 100) != 0)
        goto fail;
    return 0;
fail:
    discard();
    return -1;
}
