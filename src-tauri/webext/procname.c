#define _GNU_SOURCE
#include <dlfcn.h>
#include <pthread.h>
#include <stdarg.h>
#include <string.h>
#include <sys/prctl.h>
#include <webkit2/webkit-web-extension.h>
#include <JavaScriptCore/JSBase.h>
#ifdef __GLIBC__
#include <malloc.h>
#endif

/*
 * Loaded via LD_PRELOAD into WebKit helper subprocesses (WebKitWebProcess,
 * WebKitNetworkProcess, WebKitGPUProcess) and also registered as a WebKitGTK
 * WebExtension (for sandboxed environments where LD_PRELOAD is stripped).
 *
 * Responsibilities:
 * 1. Renames /proc/<pid>/comm to "nimble" so Linux process monitors group all
 *    browser helpers under "nimble", and sets GLib's application name to "Nimble"
 *    so PipeWire/PulseAudio audio streams appear cleanly under "Nimble".
 * 2. Hooks WebKitWebPage::send-request inside WebKitWebProcess to ensure initial
 *    HTML5 <video>/<audio> HTTP GET requests include `Range: bytes=0-` (matching
 *    Chrome, Firefox, and macOS Safari). WebKitGTK's GStreamer `WebKitWebSrc`
 *    otherwise omits `Range` on the first request, which breaks ServiceWorker
 *    media streamers and Range-only video endpoints (e.g. Telegram Web A/K,
 *    encrypted Messenger media streams, and chunked video servers).
 * 3. Clamps GStreamer's `ring-buffer-max-size` property to 0 via `g_object_set` /
 *    `g_object_set_property`. In GStreamer 1.28 + WebKitGTK 2.54 `playbin3`,
 *    enabling `urisourcebin`'s 2 MB `queue2` pull-mode ring buffer corrupts
 *    non-faststart and large `blob:` MP4 videos (>2 MB) during `Range` seeks
 *    (`qtdemux: atom has bogus size`, `h264parse: skipping leftover AVC data`,
 *    `MEDIA_ERR_DECODE`), breaking Facebook Messenger chat videos and large
 *    direct MP4 streams. Setting `ring-buffer-max-size=0` keeps `qtdemux` in
 *    clean push mode with exact `Range` seeks and zero corruption.
 */
__attribute__((constructor))
static void nimble_procname_ctor(void) {
    char current[16] = {0};
    if (prctl(PR_GET_NAME, current, 0, 0, 0) == 0 && strncmp(current, "WebKit", 6) == 0) {
        prctl(PR_SET_NAME, "nimble", 0, 0, 0);
    }
}

typedef const gchar *(*uri_req_get_str_fn)(WebKitURIRequest *);
typedef SoupMessageHeaders *(*uri_req_get_headers_fn)(WebKitURIRequest *);
typedef const char *(*soup_headers_get_one_fn)(SoupMessageHeaders *, const char *);
typedef void (*soup_headers_append_fn)(SoupMessageHeaders *, const char *, const char *);
typedef gulong (*signal_connect_data_fn)(
    gpointer, const gchar *, GCallback, gpointer, GClosureNotify, GConnectFlags);
typedef void (*g_object_set_valist_fn)(gpointer, const gchar *, va_list);
typedef void (*g_object_set_property_fn)(GObject *, const gchar *, const GValue *);
typedef GValue *(*g_value_init_fn)(GValue *, GType);
typedef void (*g_value_set_uint64_fn)(GValue *, guint64);
typedef guint64 (*g_value_get_uint64_fn)(const GValue *);
typedef void (*g_value_unset_fn)(GValue *);

static pthread_once_t gobj_syms_once = PTHREAD_ONCE_INIT;
static g_object_set_valist_fn real_g_object_set_valist = NULL;
static g_object_set_property_fn real_g_object_set_property = NULL;
static g_value_init_fn fn_g_value_init = NULL;
static g_value_set_uint64_fn fn_g_value_set_uint64 = NULL;
static g_value_get_uint64_fn fn_g_value_get_uint64 = NULL;
static g_value_unset_fn fn_g_value_unset = NULL;

static void resolve_gobj_syms(void) {
    real_g_object_set_valist =
        (g_object_set_valist_fn)dlsym(RTLD_NEXT, "g_object_set_valist");
    real_g_object_set_property =
        (g_object_set_property_fn)dlsym(RTLD_NEXT, "g_object_set_property");
    fn_g_value_init = (g_value_init_fn)dlsym(RTLD_NEXT, "g_value_init");
    fn_g_value_set_uint64 =
        (g_value_set_uint64_fn)dlsym(RTLD_NEXT, "g_value_set_uint64");
    fn_g_value_get_uint64 =
        (g_value_get_uint64_fn)dlsym(RTLD_NEXT, "g_value_get_uint64");
    fn_g_value_unset = (g_value_unset_fn)dlsym(RTLD_NEXT, "g_value_unset");
}

static void set_ring_buffer_max_size_zero(GObject *object) {
    if (!object || !real_g_object_set_property || !fn_g_value_init ||
        !fn_g_value_set_uint64 || !fn_g_value_unset) {
        return;
    }
    GValue zero = G_VALUE_INIT;
    fn_g_value_init(&zero, G_TYPE_UINT64);
    fn_g_value_set_uint64(&zero, 0);
    real_g_object_set_property(object, "ring-buffer-max-size", &zero);
    fn_g_value_unset(&zero);
}

G_MODULE_EXPORT void g_object_set(gpointer object, const gchar *first_property_name, ...) {
    pthread_once(&gobj_syms_once, resolve_gobj_syms);
    if (!real_g_object_set_valist) {
        return;
    }
    va_list args;
    va_start(args, first_property_name);
    if (first_property_name && first_property_name[0] == 'r' &&
        strcmp(first_property_name, "ring-buffer-max-size") == 0) {
        (void)va_arg(args, guint64);
        const gchar *next_prop = va_arg(args, const gchar *);
        set_ring_buffer_max_size_zero((GObject *)object);
        if (next_prop != NULL) {
            real_g_object_set_valist(object, next_prop, args);
        }
        va_end(args);
        return;
    }
    real_g_object_set_valist(object, first_property_name, args);
    va_end(args);
}

G_MODULE_EXPORT void g_object_set_property(
    GObject *object,
    const gchar *property_name,
    const GValue *value)
{
    pthread_once(&gobj_syms_once, resolve_gobj_syms);
    if (!real_g_object_set_property) {
        return;
    }
    if (property_name && property_name[0] == 'r' &&
        strcmp(property_name, "ring-buffer-max-size") == 0 &&
        value && value->g_type == G_TYPE_UINT64 &&
        fn_g_value_get_uint64 && fn_g_value_get_uint64(value) != 0) {
        set_ring_buffer_max_size_zero(object);
        return;
    }
    real_g_object_set_property(object, property_name, value);
}

static uri_req_get_str_fn fn_get_uri = NULL;
static uri_req_get_str_fn fn_get_method = NULL;
static uri_req_get_headers_fn fn_get_headers = NULL;
static soup_headers_get_one_fn fn_headers_get_one = NULL;
static soup_headers_append_fn fn_headers_append = NULL;
static signal_connect_data_fn fn_signal_connect_data = NULL;

static gboolean nimble_on_send_request(
    WebKitWebPage *page,
    WebKitURIRequest *request,
    WebKitURIResponse *redirected_response,
    gpointer user_data)
{
    (void)page;
    (void)redirected_response;
    (void)user_data;

    if (!request || !fn_get_uri || !fn_get_headers || !fn_headers_get_one || !fn_headers_append) {
        return FALSE;
    }

    const gchar *uri = fn_get_uri(request);
    if (!uri || (strncmp(uri, "http://", 7) != 0 && strncmp(uri, "https://", 8) != 0)) {
        return FALSE;
    }

    if (fn_get_method) {
        const gchar *method = fn_get_method(request);
        if (method && strcmp(method, "GET") != 0) {
            return FALSE;
        }
    }

    SoupMessageHeaders *hdrs = fn_get_headers(request);
    if (!hdrs) {
        return FALSE;
    }

    if (fn_headers_get_one(hdrs, "Range") != NULL) {
        return FALSE;
    }

    const char *dest = fn_headers_get_one(hdrs, "Sec-Fetch-Dest");
    const char *icy = fn_headers_get_one(hdrs, "Icy-Metadata");
    gboolean is_media =
        (dest != NULL && (strcmp(dest, "video") == 0 || strcmp(dest, "audio") == 0)) ||
        (icy != NULL);

    if (is_media) {
        fn_headers_append(hdrs, "Range", "bytes=0-");
    }

    return FALSE;
}

// This library is also preloaded by non-WebKit helpers, so resolve WebKit
// entry points only when running as a web extension.
static gboolean nimble_on_idle_trim(WebKitWebPage *page, WebKitUserMessage *message,
                                    gpointer user_data) {
    (void)user_data;
    const char *(*get_name)(WebKitUserMessage *) =
        dlsym(RTLD_DEFAULT, "webkit_user_message_get_name");
    const char *name = get_name ? get_name(message) : NULL;
    if (!name || strcmp(name, "nimble-idle-trim") != 0)
        return FALSE;

    WebKitFrame *(*main_frame)(WebKitWebPage *) =
        dlsym(RTLD_DEFAULT, "webkit_web_page_get_main_frame");
    JSGlobalContextRef (*js_context)(WebKitFrame *) =
        dlsym(RTLD_DEFAULT, "webkit_frame_get_javascript_global_context");
    void (*collect)(JSContextRef) = dlsym(RTLD_DEFAULT, "JSGarbageCollect");
    WebKitFrame *frame = main_frame ? main_frame(page) : NULL;
    JSGlobalContextRef context = frame && js_context ? js_context(frame) : NULL;
    if (context && collect)
        collect(context);
#ifdef __GLIBC__
    // Return already unused heap pages, never release live media buffers.
    malloc_trim(0);
#endif
    WebKitUserMessage *(*make_reply)(const char *, GVariant *) =
        dlsym(RTLD_DEFAULT, "webkit_user_message_new");
    void (*reply)(WebKitUserMessage *, WebKitUserMessage *) =
        dlsym(RTLD_DEFAULT, "webkit_user_message_send_reply");
    if (make_reply && reply)
        reply(message, make_reply("nimble-idle-trim-done", NULL));
    return TRUE;
}

static void nimble_on_page_created(
    WebKitWebExtension *extension,
    WebKitWebPage *page,
    gpointer user_data)
{
    (void)extension;
    (void)user_data;

    if (page && fn_signal_connect_data) {
        fn_signal_connect_data(page, "user-message-received", G_CALLBACK(nimble_on_idle_trim),
                               NULL, NULL, (GConnectFlags)0);
        fn_signal_connect_data(
            page,
            "send-request",
            G_CALLBACK(nimble_on_send_request),
            NULL,
            NULL,
            (GConnectFlags)0);
    }
}

G_MODULE_EXPORT void webkit_web_extension_initialize(WebKitWebExtension *extension) {
    prctl(PR_SET_NAME, "nimble", 0, 0, 0);

    typedef void (*set_app_name_fn)(const char *);
    set_app_name_fn set_app_name = (set_app_name_fn)dlsym(RTLD_DEFAULT, "g_set_application_name");
    if (set_app_name != NULL) {
        set_app_name("Nimble");
    }

    fn_signal_connect_data =
        (signal_connect_data_fn)dlsym(RTLD_DEFAULT, "g_signal_connect_data");
    fn_get_uri =
        (uri_req_get_str_fn)dlsym(RTLD_DEFAULT, "webkit_uri_request_get_uri");
    fn_get_method =
        (uri_req_get_str_fn)dlsym(RTLD_DEFAULT, "webkit_uri_request_get_http_method");
    fn_get_headers =
        (uri_req_get_headers_fn)dlsym(RTLD_DEFAULT, "webkit_uri_request_get_http_headers");
    fn_headers_get_one =
        (soup_headers_get_one_fn)dlsym(RTLD_DEFAULT, "soup_message_headers_get_one");
    fn_headers_append =
        (soup_headers_append_fn)dlsym(RTLD_DEFAULT, "soup_message_headers_append");

    if (extension && fn_signal_connect_data) {
        fn_signal_connect_data(
            extension,
            "page-created",
            G_CALLBACK(nimble_on_page_created),
            NULL,
            NULL,
            (GConnectFlags)0);
    }
}
