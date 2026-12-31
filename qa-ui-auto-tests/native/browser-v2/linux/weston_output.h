// Output proof inside the isolated Weston process. The Wayland client has
// neither this connection nor a socket or Xauthority file for the outer seat.
#pragma once
#include <stdio.h>
#include <stdlib.h>
#include <xcb/xcb.h>
#include <xcb/res.h>

enum output_status {
    CAPTURED, SHAPE, POSITION, SERVER, WINDOW, PROCESS, READBACK
};

static bool seat(xcb_connection_t *connection, xcb_screen_t *screen) {
    int fd = xcb_get_file_descriptor(connection);
    struct ucred peer;
    socklen_t length = sizeof(peer);
    if (!screen || screen->width_in_pixels != 1600 || screen->height_in_pixels != 1000 ||
        screen->root_depth != 24 || getsockopt(fd, SOL_SOCKET, SO_PEERCRED, &peer, &length) < 0 ||
        length != sizeof(peer) || peer.pid <= 1 || peer.uid != getuid() || peer.gid != getgid())
        return false;
    FILE *file = fopen("/run/qa/Xvfb.pid", "re");
    if (!file)
        return false;
    int pid = 0;
    int ok = fscanf(file, "%d", &pid);
    fclose(file);
    if (ok != 1 || peer.pid != pid)
        return false;
    const xcb_setup_t *setup = xcb_get_setup(connection);
    xcb_format_iterator_t formats = xcb_setup_pixmap_formats_iterator(setup);
    while (formats.rem && formats.data->depth != 24)
        xcb_format_next(&formats);
    if (setup->image_byte_order != XCB_IMAGE_ORDER_LSB_FIRST || !formats.rem ||
        formats.data->bits_per_pixel != 32)
        return false;
    xcb_depth_iterator_t depths = xcb_screen_allowed_depths_iterator(screen);
    for (; depths.rem; xcb_depth_next(&depths)) {
        xcb_visualtype_iterator_t visuals = xcb_depth_visuals_iterator(depths.data);
        for (; visuals.rem; xcb_visualtype_next(&visuals)) {
            xcb_visualtype_t *v = visuals.data;
            if (v->visual_id == screen->root_visual)
                return v->_class == XCB_VISUAL_CLASS_TRUE_COLOR && v->red_mask == 0xff0000 &&
                       v->green_mask == 0xff00 && v->blue_mask == 0xff;
        }
    }
    return false;
}

static xcb_window_t single_window(xcb_connection_t *c, xcb_window_t root) {
    xcb_query_tree_reply_t *tree = xcb_query_tree_reply(c, xcb_query_tree(c, root), NULL);
    xcb_window_t id = XCB_WINDOW_NONE;
    if (tree && tree->root == root && xcb_query_tree_children_length(tree) == 1)
        id = xcb_query_tree_children(tree)[0];
    free(tree);
    if (!id)
        return XCB_WINDOW_NONE;
    xcb_get_geometry_reply_t *g = xcb_get_geometry_reply(c, xcb_get_geometry(c, id), NULL);
    xcb_get_window_attributes_reply_t *a =
        xcb_get_window_attributes_reply(c, xcb_get_window_attributes(c, id), NULL);
    bool ok = g && g->root == root && g->depth == 24 && !g->x && !g->y && !g->border_width &&
              g->width == 1440 && g->height == 900 && a && a->_class == XCB_WINDOW_CLASS_INPUT_OUTPUT &&
              a->map_state == XCB_MAP_STATE_VIEWABLE;
    free(g);
    free(a);
    return ok ? id : XCB_WINDOW_NONE;
}

static bool our_window(xcb_connection_t *c, xcb_window_t window) {
    const xcb_res_client_id_spec_t spec = {window, XCB_RES_CLIENT_ID_MASK_LOCAL_CLIENT_PID};
    xcb_res_query_client_ids_reply_t *reply =
        xcb_res_query_client_ids_reply(c, xcb_res_query_client_ids(c, 1, &spec), NULL);
    bool ok = false;
    if (reply && xcb_res_query_client_ids_ids_length(reply) == 1) {
        const xcb_res_client_id_value_t *id = xcb_res_query_client_ids_ids_iterator(reply).data;
        ok = id->spec.mask == spec.mask && xcb_res_client_id_value_value_length(id) == 1 &&
             xcb_res_client_id_value_value(id)[0] == (uint32_t)getpid();
    }
    free(reply);
    return ok;
}

static int output_buffer(xcb_connection_t *c, xcb_screen_t *screen, int x, int y, xcb_window_t id) {
    xcb_get_image_cookie_t read = xcb_get_image(
        c, XCB_IMAGE_FORMAT_Z_PIXMAP, screen->root, x, y, width, height, 0xffffff);
    xcb_get_image_reply_t *pixels = xcb_get_image_reply(c, read, NULL);
    int result = -1;
    if (!pixels || pixels->depth != 24 || pixels->visual != screen->root_visual ||
        xcb_get_image_data_length(pixels) != bytes || single_window(c, screen->root) != id ||
        !our_window(c, id))
        goto done;
    // A depth-24 Xvfb image has B,G,R,padding. Normalize to opaque RGBA for
    // comparison with the exact Weston client buffer on little-endian x86-64.
    uint8_t *data = xcb_get_image_data(pixels);
    for (int i = 0; i < bytes; i += 4) {
        uint8_t b = data[i];
        data[i] = data[i + 2];
        data[i + 2] = b;
        data[i + 3] = 255;
    }
    int fd = memfd_create("bv2-output", MFD_ALLOW_SEALING | MFD_CLOEXEC);
    if (fd >= 0) {
        if (pwrite(fd, data, bytes, 0) == bytes &&
            fcntl(fd, F_ADD_SEALS, F_SEAL_SEAL | F_SEAL_WRITE | F_SEAL_GROW | F_SEAL_SHRINK) == 0)
            result = fd;
        else
            close(fd);
    }
done:
    free(pixels);
    return result;
}

static bool position(struct weston_view *v, int *x, int *y) {
    struct weston_coord a = weston_coord_surface_to_global(
        v, weston_coord_surface(0, 0, v->surface)).c;
    struct weston_coord b = weston_coord_surface_to_global(
        v, weston_coord_surface(width, 0, v->surface)).c;
    struct weston_coord d = weston_coord_surface_to_global(
        v, weston_coord_surface(0, height, v->surface)).c;
    if (!(a.x >= 0 && a.x <= 1440 - width && a.y >= 0 && a.y <= 900 - height &&
          a.x == (int)a.x && a.y == (int)a.y && b.x == a.x + width && b.y == a.y &&
          d.x == a.x && d.y == a.y + height))
        return false;
    *x = (int)a.x;
    *y = (int)a.y;
    return true;
}

static enum output_status read_seat(struct weston_view *view, uint32_t *fields, int *fd) {
    int x = 0, y = 0;
    if (view && !position(view, &x, &y))
        return POSITION;
    if (!getenv("DISPLAY") || strcmp(getenv("DISPLAY"), ":94") ||
        !getenv("XAUTHORITY") || strcmp(getenv("XAUTHORITY"), "/run/qa/outer"))
        return SERVER;
    int number = -1;
    xcb_connection_t *connection = xcb_connect(":94", &number);
    enum output_status status = SERVER;
    if (xcb_connection_has_error(connection) || number != 0)
        goto done;
    xcb_screen_iterator_t screens = xcb_setup_roots_iterator(xcb_get_setup(connection));
    if (screens.rem != 1 || !seat(connection, screens.data))
        goto done;
    xcb_window_t window = single_window(connection, screens.data->root);
    status = WINDOW;
    if (!window)
        goto done;
    status = PROCESS;
    if (!our_window(connection, window))
        goto done;
    if (!view) {
        // Initial fixture setup only, before admitting any client. Never move
        // a pointer during a measurement or mask pixels at its old position.
        xcb_window_t root = screens.data->root;
        xcb_void_cookie_t warp = xcb_warp_pointer_checked(
            connection, XCB_WINDOW_NONE, root, 0, 0, 0, 0, 12, 5);
        xcb_generic_error_t *error = xcb_request_check(connection, warp);
        xcb_query_pointer_reply_t *point =
            xcb_query_pointer_reply(connection, xcb_query_pointer(connection, root), NULL);
        status = !error && point && point->same_screen && point->child == window &&
                 point->root_x == 12 && point->root_y == 5 ? CAPTURED : READBACK;
        free(error);
        free(point);
        goto done;
    }
    *fd = output_buffer(connection, screens.data, x, y, window);
    status = READBACK;
    if (*fd >= 0) {
        fields[0] = window;
        fields[1] = x;
        fields[2] = y;
        status = CAPTURED;
    }
done:
    xcb_disconnect(connection);
    return status;
}
