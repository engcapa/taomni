// Controlled opaque buffer for the isolated Wayland witness. No client input.
#define _GNU_SOURCE
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>
#include <string.h>
#include <sys/mman.h>
#include <wayland-client.h>
#include "xdg-shell.h"

enum { width = 800, height = 500, bytes = width * height * 4 };
static struct wl_shm *shm;
static struct xdg_wm_base *desktop;
static struct wl_compositor *compositor;
static int configured;

static void bind_global(void *data, struct wl_registry *registry, uint32_t id,
                        const char *name, uint32_t version) {
    (void)data;
    (void)version;
    if (!strcmp(name, wl_shm_interface.name))
        shm = wl_registry_bind(registry, id, &wl_shm_interface, 1);
    if (!strcmp(name, wl_compositor_interface.name))
        compositor = wl_registry_bind(registry, id, &wl_compositor_interface, 1);
    if (!strcmp(name, xdg_wm_base_interface.name))
        desktop = wl_registry_bind(registry, id, &xdg_wm_base_interface, 1);
}

static void remove_global(void *data, struct wl_registry *registry, uint32_t id) {
    (void)data;
    (void)registry;
    (void)id;
}

static void ping(void *data, struct xdg_wm_base *base, uint32_t serial) {
    (void)data;
    xdg_wm_base_pong(base, serial);
}

static void configure(void *data, struct xdg_surface *surface, uint32_t serial) {
    (void)data;
    xdg_surface_ack_configure(surface, serial);
    configured = 1;
}

static const struct wl_registry_listener globals = {bind_global, remove_global};
static const struct xdg_wm_base_listener wm = {.ping = ping};
static const struct xdg_surface_listener xdg = {.configure = configure};

int main(int argc, char **argv) {
    if (argc != 2 || (strcmp(argv[1], "white") && strcmp(argv[1], "marked") &&
                      strcmp(argv[1], "color")) ||
        !getuid() || getenv("DISPLAY") || getenv("XAUTHORITY") || getenv("WAYLAND_SOCKET") ||
        !getenv("WAYLAND_DISPLAY") || strcmp(getenv("WAYLAND_DISPLAY"), "/run/bv2-wayland"))
        return 2;
    struct wl_display *screen = wl_display_connect(NULL);
    if (!screen)
        return 3;
    struct wl_registry *registry = wl_display_get_registry(screen);
    wl_registry_add_listener(registry, &globals, NULL);
    if (wl_display_roundtrip(screen) < 0 || !shm || !desktop || !compositor)
        return 4;
    xdg_wm_base_add_listener(desktop, &wm, NULL);
    struct wl_surface *content = wl_compositor_create_surface(compositor);
    struct xdg_surface *root = xdg_wm_base_get_xdg_surface(desktop, content);
    xdg_surface_add_listener(root, &xdg, NULL);
    struct xdg_toplevel *top = xdg_surface_get_toplevel(root);
    wl_surface_commit(content);
    while (!configured)
        if (wl_display_dispatch(screen) < 0)
            return 5;
    int fd = memfd_create("bv2-client", MFD_CLOEXEC);
    if (fd < 0 || ftruncate(fd, bytes))
        return 6;
    uint32_t *pixels = mmap(NULL, bytes, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    if (pixels == MAP_FAILED)
        return 7;
    memset(pixels, 0xff, bytes);
    if (!strcmp(argv[1], "marked"))
        pixels[width * height / 2 + width / 2] = 0xff000000;
    if (!strcmp(argv[1], "color"))
        pixels[width * height / 2 + width / 2] = 0xff1357ae;
    munmap(pixels, bytes);
    struct wl_shm_pool *pool = wl_shm_create_pool(shm, fd, bytes);
    struct wl_buffer *buffer = wl_shm_pool_create_buffer(
        pool, 0, width, height, width * 4, WL_SHM_FORMAT_ARGB8888);
    wl_shm_pool_destroy(pool);
    close(fd);
    wl_surface_attach(content, buffer, 0, 0);
    wl_surface_damage(content, 0, 0, width, height);
    wl_surface_commit(content);
    if (wl_display_roundtrip(screen) < 0)
        return 8;
    // The outer harness closes the single-use test with one newline over stdin.
    if (getchar() != '\n')
        return 9;
    xdg_toplevel_destroy(top);
    xdg_surface_destroy(root);
    wl_surface_destroy(content);
    wl_buffer_destroy(buffer);
    xdg_wm_base_destroy(desktop);
    wl_shm_destroy(shm);
    wl_compositor_destroy(compositor);
    wl_registry_destroy(registry);
    wl_display_flush(screen);
    wl_display_disconnect(screen);
    return 0;
}
