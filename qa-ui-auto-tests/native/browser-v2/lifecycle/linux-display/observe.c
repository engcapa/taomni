// Linux display prerequisite for the offline viewer. This is not a CEF test.
#define _GNU_SOURCE
#include <gtk/gtk.h>
#include <gdk/gdkwayland.h>
#include <gdk/gdkx.h>
#include <webkit2/webkit2.h>
#include <wayland-client.h>
#include <stdint.h>
#include <stdio.h>
#include <sys/socket.h>
#include <unistd.h>

static const char *title = "Taomni local display control";
static const char html[] =
    "<!doctype html><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'\">"
    "<title>Taomni local display control</title>"
    "<style>body{margin:0;background:#2672b2}div{width:50vw;height:100vh;background:#dc923a}</style><div></div>";
static GtkWidget *window;
static gboolean loaded, requested, paints, pixels, frame;
static struct wl_callback *pending;

static void finish_if_ready(void) {
    if (pixels && paints && frame) gtk_main_quit();
}

static void presented(void *data, struct wl_callback *callback, uint32_t timestamp) {
    if (callback != pending) g_error("Unexpected Wayland frame callback");
    wl_callback_destroy(callback);
    pending = NULL;
    frame = TRUE;
    finish_if_ready();
}

static const struct wl_callback_listener listener = {.done = presented};

static void painted(GdkFrameClock *clock, gpointer context) {
    if (!pixels) return;
    paints = TRUE;
    finish_if_ready();
}

static uint32_t rgb_at(cairo_surface_t *image, int x, int y) {
    const unsigned char *row = cairo_image_surface_get_data(image) + y * cairo_image_surface_get_stride(image);
    return ((const uint32_t *)row)[x] & 0xffffff;
}

static void received(GObject *source, GAsyncResult *result, gpointer context) {
    GError *error = NULL;
    cairo_surface_t *image = webkit_web_view_get_snapshot_finish(WEBKIT_WEB_VIEW(source), result, &error);
    if (!image || error || cairo_surface_status(image) != CAIRO_STATUS_SUCCESS ||
        cairo_surface_get_type(image) != CAIRO_SURFACE_TYPE_IMAGE ||
        (cairo_image_surface_get_format(image) != CAIRO_FORMAT_ARGB32 &&
         cairo_image_surface_get_format(image) != CAIRO_FORMAT_RGB24)) {
        g_error("Missing WebKit image");
    }
    cairo_surface_flush(image);
    int width = cairo_image_surface_get_width(image);
    int height = cairo_image_surface_get_height(image);
    if (width != 800 || height != 500) g_error("Unexpected size %d x %d", width, height);
    unsigned left = rgb_at(image, 200, 250), right = rgb_at(image, 600, 250);
    cairo_surface_destroy(image);
    g_print("WebKit image %d x %d, RGB %06x %06x\n", width, height, left, right);
    if (left != 0xdc923a || right != 0x2672b2) g_error("Unexpected offline frame");

    GdkWindow *surface = gtk_widget_get_window(window);
    if (!gtk_widget_get_mapped(window) || !surface || !gdk_window_is_viewable(surface)) {
        g_error("Application window is not mapped");
    }
    if (GDK_IS_WAYLAND_WINDOW(surface)) {
        struct wl_surface *wl = gdk_wayland_window_get_wl_surface(surface);
        if (!wl || !(pending = wl_surface_frame(wl)) || wl_callback_add_listener(pending, &listener, NULL)) {
            g_error("Cannot observe Wayland surface");
        }
    } else {
        XWindowAttributes attributes;
        if (!GDK_IS_X11_WINDOW(surface) ||
            !XGetWindowAttributes(GDK_WINDOW_XDISPLAY(surface), GDK_WINDOW_XID(surface), &attributes) ||
            attributes.map_state != IsViewable || attributes.width != width || attributes.height != height) {
            g_error("Missing X11 application window");
        }
        frame = TRUE;
    }
    pixels = TRUE;
    g_signal_connect(gtk_widget_get_frame_clock(window), "after-paint", G_CALLBACK(painted), NULL);
    gtk_widget_queue_draw(window);
}

static void observe(WebKitWebView *view) {
    if (loaded && !requested && !g_strcmp0(webkit_web_view_get_uri(view), "about:blank") &&
        !g_strcmp0(webkit_web_view_get_title(view), title)) {
        requested = TRUE;
        webkit_web_view_get_snapshot(view, WEBKIT_SNAPSHOT_REGION_VISIBLE,
                                     WEBKIT_SNAPSHOT_OPTIONS_NONE, NULL, received, NULL);
    }
}

static void on_title(WebKitWebView *view, GParamSpec *spec, void *data) { observe(view); }

static void on_load(WebKitWebView *view, WebKitLoadEvent stage, void *data) {
    if (stage == WEBKIT_LOAD_FINISHED) {
        loaded = TRUE;
        observe(view);
    }
}

static gboolean timed_out(gpointer context) {
    g_printerr("Display timeout, loaded=%d requested=%d paints=%d pixels=%d frame=%d\n",
               loaded, requested, paints, pixels, frame);
    gtk_main_quit();
    return G_SOURCE_REMOVE;
}

static gboolean check_peer(int fd, const char *expected) {
    struct ucred peer;
    socklen_t size = sizeof(peer);
    if (fd < 0 || getsockopt(fd, SOL_SOCKET, SO_PEERCRED, &peer, &size) ||
        size != sizeof(peer) || peer.uid != getuid() || peer.pid <= 1) return FALSE;
    char pid[32];
    snprintf(pid, sizeof(pid), "%d", peer.pid);
    g_print("Display peer pid %s, uid %u\n", pid, peer.uid);
    return !g_strcmp0(pid, expected);
}

int main(int argc, char **argv) {
    if (argc != 3 || getuid() == 0 || getenv("WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS")) return 2;
    if (!gtk_init_check(NULL, NULL)) return 3;
    GdkDisplay *display = gdk_display_get_default();
    g_print("Backend %s, display %s, GTK type %s\n", argv[1], gdk_display_get_name(display),
            G_OBJECT_TYPE_NAME(display));
    if (!g_strcmp0(argv[1], "wayland")) {
        if (getenv("DISPLAY") || !GDK_IS_WAYLAND_DISPLAY(display) ||
            !check_peer(wl_display_get_fd(gdk_wayland_display_get_wl_display(display)), argv[2])) return 4;
    } else if (!g_strcmp0(argv[1], "xwayland") || !g_strcmp0(argv[1], "x11")) {
        if (getenv("WAYLAND_DISPLAY") || !GDK_IS_X11_DISPLAY(display) ||
            !check_peer(ConnectionNumber(gdk_x11_display_get_xdisplay(display)), argv[2])) return 5;
    } else return 6;

    WebKitWebContext *ctx = webkit_web_context_new_ephemeral();
    webkit_web_context_set_sandbox_enabled(ctx, TRUE);
    webkit_web_context_set_automation_allowed(ctx, FALSE);
    if (!webkit_web_context_get_sandbox_enabled(ctx)) return 7;
    g_print("WebKit %d.%d.%d, ephemeral, sandbox requested\n", webkit_get_major_version(),
            webkit_get_minor_version(), webkit_get_micro_version());
    window = gtk_window_new(GTK_WINDOW_TOPLEVEL);
    gtk_window_set_decorated(GTK_WINDOW(window), FALSE);
    gtk_window_set_default_size(GTK_WINDOW(window), 800, 500);
    WebKitWebView *view = WEBKIT_WEB_VIEW(webkit_web_view_new_with_context(ctx));
    webkit_settings_set_enable_javascript(webkit_web_view_get_settings(view), FALSE);
    gtk_container_add(GTK_CONTAINER(window), GTK_WIDGET(view));
    g_signal_connect(view, "load-changed", G_CALLBACK(on_load), NULL);
    g_signal_connect(view, "notify::title", G_CALLBACK(on_title), NULL);
    gtk_widget_show_all(window);
    g_timeout_add_seconds(45, timed_out, NULL);
    webkit_web_view_load_html(view, html, NULL);
    gtk_main();
    gtk_widget_destroy(window);
    g_object_unref(ctx);
    if (!pixels || !paints || !frame) return 8;
    g_print("Observed offline content and post-snapshot frame on %s\n", argv[1]);
    return 0;
}
