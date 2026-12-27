// WebKitGTK supplies Fetch Metadata only after navigation policy. Check it
// inside the sandbox at the last cancellable point, including on redirects.
// An isolated script world handles trusted top-level link gestures. No
// binding is installed in the page world. No page script or network I/O.
#include <webkit2/webkit-web-extension.h>

typedef struct {
    GHashTable *origins;
    gchar *explicit_uri;
    gchar *document;
} Guard;

static void destroy_guard(gpointer data)
{
    Guard *guard = data;
    g_hash_table_unref(guard->origins);
    g_free(guard->explicit_uri);
    g_free(guard->document);
    g_free(guard);
}

static gchar *origin_of(const gchar *uri)
{
    g_autoptr(GUri) parsed = g_uri_parse(uri, G_URI_FLAGS_SCHEME_NORMALIZE | G_URI_FLAGS_ENCODED, NULL);
    if (!parsed || !g_uri_get_host(parsed))
        return NULL;
    return g_uri_join(G_URI_FLAGS_NONE, g_uri_get_scheme(parsed), NULL,
                      g_uri_get_host(parsed), g_uri_get_port(parsed), "", NULL, NULL);
}

static gboolean configure(WebKitWebPage *page, WebKitUserMessage *message, Guard *guard)
{
    const gchar *name = webkit_user_message_get_name(message);
    if (g_str_equal(name, "tao-bind-document")) {
        GVariant *params = webkit_user_message_get_parameters(message);
        if (!params || !g_variant_is_of_type(params, G_VARIANT_TYPE("(ss)")))
            return FALSE;
        const gchar *uri, *token;
        g_variant_get(params, "(&s&s)", &uri, &token);
        if (g_strcmp0(webkit_web_page_get_uri(page), uri))
            return FALSE;
        g_free(guard->document);
        guard->document = g_strdup(token);
        webkit_user_message_send_reply(message, webkit_user_message_new("tao-bound", NULL));
        return TRUE;
    }
    gboolean explicit_get = g_str_equal(name, "tao-explicit-get");
    if (!explicit_get && !g_str_equal(name, "tao-check-origin"))
        return FALSE;
    GVariant *value = webkit_user_message_get_parameters(message);
    if (!value || !g_variant_is_of_type(value, G_VARIANT_TYPE_STRING))
        return FALSE;
    const gchar *uri = g_variant_get_string(value, NULL);
    g_autofree gchar *origin = origin_of(uri);
    if (!origin)
        return FALSE;
    g_clear_pointer(&guard->explicit_uri, g_free);
    if (explicit_get) {
        if (g_hash_table_contains(guard->origins, origin))
            guard->explicit_uri = g_strdup(uri);
    } else {
        if (g_hash_table_size(guard->origins) >= 64 &&
            !g_hash_table_contains(guard->origins, origin))
            return FALSE;
        g_hash_table_add(guard->origins, g_steal_pointer(&origin));
    }
    webkit_user_message_send_reply(message, webkit_user_message_new("tao-guard-ready", NULL));
    return TRUE;
}

static gboolean check_request(WebKitWebPage *page, WebKitURIRequest *request,
                              WebKitURIResponse *redirect, Guard *guard)
{
    if (!g_hash_table_size(guard->origins))
        return FALSE;
    const gchar *uri = webkit_uri_request_get_uri(request);
    if (!uri)
        return TRUE;
    if (!g_str_has_prefix(uri, "http:") && !g_str_has_prefix(uri, "https:"))
        return FALSE;
    g_autofree gchar *origin = origin_of(uri);
    if (!origin)
        return TRUE;
    if (!g_hash_table_contains(guard->origins, origin))
        return FALSE;
    SoupMessageHeaders *headers = webkit_uri_request_get_http_headers(request);
    if (!headers)
        return TRUE;
    const gchar *site = soup_message_headers_get_list(headers, "Sec-Fetch-Site");
    if (!redirect && !g_strcmp0(site, "none") && !g_strcmp0(guard->explicit_uri, uri) &&
        !g_strcmp0(webkit_uri_request_get_http_method(request), "GET") &&
        !g_strcmp0(soup_message_headers_get_one(headers, "Sec-Fetch-Dest"), "document")) {
        g_clear_pointer(&guard->explicit_uri, g_free);
        return FALSE;
    }
    return g_strcmp0(site, "same-origin") != 0;
}

static void page_created(WebKitWebExtension *extension, WebKitWebPage *page, gpointer unused)
{
    Guard *guard = g_new0(Guard, 1);
    guard->origins = g_hash_table_new_full(g_str_hash, g_str_equal, g_free, NULL);
    g_object_set_data_full(G_OBJECT(page), "tao-fetch-guard", guard, destroy_guard);
    g_signal_connect(page, "send-request", G_CALLBACK(check_request), guard);
    g_signal_connect(page, "user-message-received", G_CALLBACK(configure), guard);
}

static gboolean flag(JSCValue *obj, const gchar *name, gboolean expected)
{
    g_autoptr(JSCValue) value = jsc_value_object_get_property(obj, name);
    return value && jsc_value_is_boolean(value) && jsc_value_to_boolean(value) == expected;
}

static gchar *string_property(JSCValue *obj, const gchar *name)
{
    g_autoptr(JSCValue) value = jsc_value_object_get_property(obj, name);
    return value && jsc_value_is_string(value) ? jsc_value_to_string(value) : NULL;
}

static void release_page(gpointer data)
{
    g_weak_ref_clear(data);
    g_free(data);
}

// Installed only on the main frame in a private world. A page cannot call
// this function, forge isTrusted or replace the native DOM accessors here.
static void link_click(JSCValue *event, gpointer data)
{
    g_autoptr(WebKitWebPage) page = g_weak_ref_get(data);
    Guard *guard = page ? g_object_get_data(G_OBJECT(page), "tao-fetch-guard") : NULL;
    if (!guard || !guard->document || !flag(event, "isTrusted", TRUE) ||
        !flag(event, "cancelable", TRUE) || !flag(event, "defaultPrevented", FALSE) ||
        !flag(event, "ctrlKey", FALSE) || !flag(event, "altKey", FALSE) ||
        !flag(event, "metaKey", FALSE))
        return;
    g_autoptr(JSCValue) button = jsc_value_object_get_property(event, "button");
    g_autoptr(JSCValue) node = jsc_value_object_get_property(event, "target");
    if (!jsc_value_is_number(button) || jsc_value_to_int32(button) != 0 ||
        !jsc_value_is_object(node))
        return;
    g_autoptr(JSCValue) anchor = jsc_value_object_invoke_method(node, "closest",
        G_TYPE_STRING, "a[href]", G_TYPE_NONE);
    if (!anchor || !jsc_value_is_object(anchor) || !flag(anchor, "isConnected", TRUE))
        return;
    g_autofree gchar *target = string_property(anchor, "target");
    g_autofree gchar *rel = string_property(anchor, "rel");
    g_autoptr(JSCValue) download = jsc_value_object_invoke_method(anchor, "hasAttribute",
        G_TYPE_STRING, "download", G_TYPE_NONE);
    if (!target || !rel || !download || !jsc_value_is_boolean(download))
        return;
    gboolean save = jsc_value_to_boolean(download);
    if (save ? (!flag(event, "shiftKey", TRUE) || *target) :
               (!flag(event, "shiftKey", FALSE) || g_ascii_strcasecmp(target, "_blank")))
        return;
    g_auto(GStrv) tokens = g_strsplit_set(rel, " \t\n\r\f", -1);
    for (gchar **it = tokens; *it; it++)
        if (!g_ascii_strcasecmp(*it, "opener"))
            return;
    g_autoptr(JSCValue) window = jsc_value_object_get_property(event, "currentTarget");
    g_autofree gchar *source = string_property(window, "origin");
    g_autofree gchar *dest = string_property(anchor, "origin");
    g_autofree gchar *href = string_property(anchor, "href");
    if (!source || !href || g_strcmp0(source, dest) ||
        (!g_str_has_prefix(source, "http://") && !g_str_has_prefix(source, "https://")))
        return;
    g_autoptr(JSCValue) result = jsc_value_object_invoke_method(event, "preventDefault", G_TYPE_NONE);
    if (!flag(event, "defaultPrevented", TRUE))
        return;
    GVariant *args = g_variant_new("(sss)", guard->document, source, href);
    WebKitUserMessage *message = webkit_user_message_new(save ? "tao-save-link" : "tao-open-link", args);
    webkit_web_page_send_message_to_view(page, message, NULL, NULL, NULL);
}

static void bind_click(WebKitScriptWorld *world, WebKitWebPage *page, WebKitFrame *frame, gpointer unused)
{
    if (!webkit_frame_is_main_frame(frame))
        return;
    Guard *guard = g_object_get_data(G_OBJECT(page), "tao-fetch-guard");
    if (guard)
        g_clear_pointer(&guard->document, g_free);
    g_autoptr(JSCContext) context = webkit_frame_get_js_context_for_script_world(frame, world);
    g_autoptr(JSCValue) window = jsc_context_get_global_object(context);
    GWeakRef *weak = g_new0(GWeakRef, 1);
    g_weak_ref_init(weak, page);
    g_autoptr(JSCValue) handler = jsc_value_new_function(context, NULL, G_CALLBACK(link_click),
        weak, release_page, G_TYPE_NONE, 1, JSC_TYPE_VALUE);
    g_autoptr(JSCValue) listener = jsc_value_object_invoke_method(window, "addEventListener",
        G_TYPE_STRING, "click", JSC_TYPE_VALUE, handler, G_TYPE_NONE);
}

G_MODULE_EXPORT void webkit_web_extension_initialize(WebKitWebExtension *extension)
{
    WebKitScriptWorld *world = webkit_script_world_new();
    g_object_set_data_full(G_OBJECT(extension), "tao-link-world", world, g_object_unref);
    g_signal_connect(world, "window-object-cleared", G_CALLBACK(bind_click), NULL);
    g_signal_connect(extension, "page-created", G_CALLBACK(page_created), NULL);
}
