// WebKitGTK supplies Fetch Metadata only after navigation policy. Check it
// inside the sandbox at the last cancellable point, including on redirects.
// No JavaScript bindings, application IPC, page content or network I/O.
#include <webkit2/webkit-web-extension.h>

typedef struct {
    GHashTable *origins;
    gchar *explicit_uri;
} Guard;

static void destroy_guard(gpointer data)
{
    Guard *guard = data;
    g_hash_table_unref(guard->origins);
    g_free(guard->explicit_uri);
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

G_MODULE_EXPORT void webkit_web_extension_initialize(WebKitWebExtension *extension)
{
    g_signal_connect(extension, "page-created", G_CALLBACK(page_created), NULL);
}
