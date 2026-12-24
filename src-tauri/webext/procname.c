#define _GNU_SOURCE
#include <dirent.h>
#include <dlfcn.h>
#include <pthread.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/prctl.h>
#include <unistd.h>
#include <webkit2/webkit-web-extension.h>
#include <JavaScriptCore/JSBase.h>
#ifdef NIMBLE_HAS_GST_WEBRTC
#define GST_USE_UNSTABLE_API
#include <gst/gst.h>
#include <gst/webrtc/ice.h>
#endif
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
 * 4. Bridges two GStreamer 1.28 + WebKitGTK 2.54 WebRTC interop bugs inside
 *    WebKitWebProcess (dynamically resolved via dlsym so non-WebKit helpers
 *    incur zero GStreamer dependencies):
 *    a) Decodes `NBL1/`-escaped remote ICE `ice-ufrag` / `ice-pwd` credentials
 *       (and remote candidate `ufrag` tokens) on `GstWebRTCICEClass` right before
 *       forwarding to WebKit's `librice` ICE agent. GStreamer `webrtcbin`
 *       strictly rejects `-`, `_`, and `=` in remote ICE credentials (breaking
 *       Google Meet SFUs whose base64/base64url ICE credentials always contain
 *       `=` and often `-`), whereas `librice` accepts them natively.
 *    b) Reconciles `GstWebRTCRTPTransceiver::codec-preferences` when WebKitGTK's
 *       `replaceTrack()` updates `a-msid` in `codec-preferences` on an already
 *       negotiated sink pad whose caps still carry the original `a-msid`, which
 *       otherwise fails the next `createOffer()` with
 *       "Caps negotiation on pad sink_N failed against codec preferences".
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

static void *resolve_gobj_sym(void *gobj_handle, const char *name) {
    void *sym = dlsym(RTLD_NEXT, name);
    if (!sym && gobj_handle) {
        sym = dlsym(gobj_handle, name);
    }
    return sym;
}

static void resolve_gobj_syms(void) {
    // When loaded as a WebKitWebExtension via dlopen (without LD_PRELOAD),
    // libgobject-2.0.so.0 appears earlier in the search order so RTLD_NEXT returns NULL.
    // Opening libgobject-2.0.so.0 with RTLD_NOLOAD safely resolves the real GObject symbols
    // without ever recursing into our own g_object_set / g_object_set_property exports.
    void *gobj_handle = dlopen("libgobject-2.0.so.0", RTLD_LAZY | RTLD_NOLOAD);
    real_g_object_set_valist =
        (g_object_set_valist_fn)resolve_gobj_sym(gobj_handle, "g_object_set_valist");
    real_g_object_set_property =
        (g_object_set_property_fn)resolve_gobj_sym(gobj_handle, "g_object_set_property");
    fn_g_value_init = (g_value_init_fn)resolve_gobj_sym(gobj_handle, "g_value_init");
    fn_g_value_set_uint64 =
        (g_value_set_uint64_fn)resolve_gobj_sym(gobj_handle, "g_value_set_uint64");
    fn_g_value_get_uint64 =
        (g_value_get_uint64_fn)resolve_gobj_sym(gobj_handle, "g_value_get_uint64");
    fn_g_value_unset = (g_value_unset_fn)resolve_gobj_sym(gobj_handle, "g_value_unset");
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

static volatile int nimble_live_web_pages = 0;

static void nimble_on_page_finalized(gpointer data, GObject *where_the_object_was) {
    (void)data;
    (void)where_the_object_was;
    int prev = __atomic_fetch_sub(&nimble_live_web_pages, 1, __ATOMIC_RELAXED);
    if (prev <= 1) {
        __atomic_store_n(&nimble_live_web_pages, 0, __ATOMIC_RELAXED);
    }
}

static guint64 nimble_read_proc_kb_field(const char *path, const char *prefix) {
    FILE *fp = fopen(path, "r");
    if (!fp) {
        return 0;
    }
    char line[256];
    size_t plen = strlen(prefix);
    guint64 kb = 0;
    while (fgets(line, sizeof(line), fp) != NULL) {
        if (strncmp(line, prefix, plen) == 0) {
            unsigned long long val = 0;
            if (sscanf(line + plen, "%llu", &val) == 1) {
                kb = (guint64)val;
            }
            break;
        }
    }
    fclose(fp);
    return kb;
}

static guint64 nimble_parse_drm_size_bytes(const char *val_str) {
    unsigned long long val = 0;
    char unit[16] = {0};
    int matched = sscanf(val_str, "%llu %15s", &val, unit);
    if (matched < 1 || val == 0) {
        return 0;
    }
    guint64 mult = 1ULL;
    if (matched >= 2) {
        if (strcmp(unit, "KiB") == 0 || strcmp(unit, "kB") == 0) {
            mult = 1024ULL;
        } else if (strcmp(unit, "MiB") == 0 || strcmp(unit, "MB") == 0) {
            mult = 1024ULL * 1024ULL;
        } else if (strcmp(unit, "GiB") == 0 || strcmp(unit, "GB") == 0) {
            mult = 1024ULL * 1024ULL * 1024ULL;
        }
    }
    return (guint64)val * mult;
}

static guint64 nimble_self_drm_sys_bytes(void) {
    DIR *dir = opendir("/proc/self/fdinfo");
    if (!dir) {
        return 0;
    }
    guint64 seen_clients[32];
    size_t seen_count = 0;
    guint64 total_bytes = 0;
    struct dirent *ent = NULL;
    char path[128];
    char line[256];
    while ((ent = readdir(dir)) != NULL) {
        if (ent->d_name[0] < '0' || ent->d_name[0] > '9') {
            continue;
        }
        int n = snprintf(path, sizeof(path), "/proc/self/fdinfo/%s", ent->d_name);
        if (n <= 0 || (size_t)n >= sizeof(path)) {
            continue;
        }
        FILE *fp = fopen(path, "r");
        if (!fp) {
            continue;
        }
        gboolean has_client = FALSE;
        guint64 client_id = 0;
        guint64 fd_bytes = 0;
        while (fgets(line, sizeof(line), fp) != NULL) {
            if (strncmp(line, "drm-client-id:", 14) == 0) {
                unsigned long long cid = 0;
                if (sscanf(line + 14, "%llu", &cid) == 1) {
                    has_client = TRUE;
                    client_id = (guint64)cid;
                }
            } else if (strncmp(line, "drm-resident-gtt:", 17) == 0) {
                fd_bytes += nimble_parse_drm_size_bytes(line + 17);
            } else if (strncmp(line, "drm-resident-system0:", 21) == 0) {
                fd_bytes += nimble_parse_drm_size_bytes(line + 21);
            } else if (strncmp(line, "drm-resident-system:", 20) == 0) {
                fd_bytes += nimble_parse_drm_size_bytes(line + 20);
            }
        }
        fclose(fp);
        if (!has_client || fd_bytes == 0) {
            continue;
        }
        gboolean duplicate = FALSE;
        for (size_t i = 0; i < seen_count; i++) {
            if (seen_clients[i] == client_id) {
                duplicate = TRUE;
                break;
            }
        }
        if (!duplicate) {
            if (seen_count < 32) {
                seen_clients[seen_count++] = client_id;
            }
            total_bytes += fd_bytes;
        }
    }
    closedir(dir);
    return total_bytes;
}

static guint64 nimble_self_memory_bytes(void) {
    guint64 cpu_bytes = 0;
    guint64 pss_kb = nimble_read_proc_kb_field("/proc/self/smaps_rollup", "Pss:");
    if (pss_kb > 0) {
        cpu_bytes = pss_kb * 1024ULL;
    } else {
        guint64 rss_kb = nimble_read_proc_kb_field("/proc/self/status", "VmRSS:");
        cpu_bytes = rss_kb * 1024ULL;
    }
    return cpu_bytes + nimble_self_drm_sys_bytes();
}

// This library is also preloaded by non-WebKit helpers, so resolve WebKit
// entry points only when running as a web extension.
static gboolean nimble_on_idle_trim(WebKitWebPage *page, WebKitUserMessage *message,
                                    gpointer user_data) {
    (void)user_data;
    const char *(*get_name)(WebKitUserMessage *) =
        dlsym(RTLD_DEFAULT, "webkit_user_message_get_name");
    const char *name = get_name ? get_name(message) : NULL;
    if (!name)
        return FALSE;

    if (strcmp(name, "nimble-tab-mem") == 0) {
        WebKitUserMessage *(*make_reply)(const char *, GVariant *) =
            dlsym(RTLD_DEFAULT, "webkit_user_message_new");
        void (*reply)(WebKitUserMessage *, WebKitUserMessage *) =
            dlsym(RTLD_DEFAULT, "webkit_user_message_send_reply");
        GVariant *(*variant_new)(const gchar *, ...) =
            dlsym(RTLD_DEFAULT, "g_variant_new");
        if (make_reply && reply && variant_new) {
            guint64 pid = (guint64)getpid();
            guint64 mem_bytes = nimble_self_memory_bytes();
            int count = __atomic_load_n(&nimble_live_web_pages, __ATOMIC_RELAXED);
            guint32 pages = count > 0 ? (guint32)count : 1U;
            GVariant *params = variant_new("(ttu)", pid, mem_bytes, pages);
            reply(message, make_reply("nimble-tab-mem-reply", params));
        }
        return TRUE;
    }

    if (strcmp(name, "nimble-idle-trim") != 0)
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

    if (page) {
        __atomic_fetch_add(&nimble_live_web_pages, 1, __ATOMIC_RELAXED);
        void (*weak_ref)(GObject *, GWeakNotify, gpointer) =
            dlsym(RTLD_DEFAULT, "g_object_weak_ref");
        if (weak_ref) {
            weak_ref((GObject *)page, nimble_on_page_finalized, NULL);
        }
    }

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

#ifdef NIMBLE_HAS_GST_WEBRTC
typedef gboolean (*gst_is_initialized_fn)(void);
typedef void (*gst_init_fn)(int *, char ***);
typedef GType (*gst_type_fn)(void);
typedef GstIterator *(*gst_elem_iter_pads_fn)(GstElement *);
typedef GstIteratorResult (*gst_iter_next_fn)(GstIterator *, GValue *);
typedef void (*gst_iter_free_fn)(GstIterator *);
typedef GstCaps *(*gst_pad_get_caps_fn)(GstPad *);
typedef gboolean (*gst_caps_can_intersect_fn)(const GstCaps *, const GstCaps *);
typedef GstCaps *(*gst_caps_copy_fn)(const GstCaps *);
typedef guint (*gst_caps_get_size_fn)(const GstCaps *);
typedef GstStructure *(*gst_caps_get_struct_fn)(const GstCaps *, guint);
typedef void (*gst_struct_remove_field_fn)(GstStructure *, const gchar *);
typedef void (*gst_mini_obj_unref_fn)(GstMiniObject *);
typedef gpointer (*g_type_class_ref_fn)(GType);
typedef void (*g_type_class_unref_fn)(gpointer);
typedef const gchar *(*g_type_name_fn)(GType);
typedef gboolean (*g_type_check_inst_is_a_fn)(GTypeInstance *, GType);
typedef guint (*g_signal_lookup_fn)(const gchar *, GType);
typedef gulong (*g_signal_add_hook_fn)(guint, GQuark, GSignalEmissionHook, gpointer, GDestroyNotify);
typedef void (*g_object_get_property_fn)(GObject *, const gchar *, GValue *);
typedef gpointer (*g_object_get_data_fn)(GObject *, const gchar *);
typedef void (*g_object_set_data_fn)(GObject *, const gchar *, gpointer);
typedef void (*g_object_unref_fn)(gpointer);
typedef gpointer (*g_value_get_obj_fn)(const GValue *);
typedef gpointer (*g_value_get_boxed_fn)(const GValue *);
typedef void (*g_value_set_boxed_fn)(GValue *, gconstpointer);
typedef GValue *(*g_value_reset_fn)(GValue *);

typedef gboolean (*ice_set_remote_creds_fn)(
    GstWebRTCICE *, GstWebRTCICEStream *, const gchar *, const gchar *);
typedef void (*ice_add_candidate_fn)(
    GstWebRTCICE *, GstWebRTCICEStream *, const gchar *, GstPromise *);

static gst_is_initialized_fn fn_gst_is_initialized = NULL;
static gst_init_fn fn_gst_init = NULL;
static gst_type_fn fn_gst_bin_get_type = NULL;
static gst_type_fn fn_gst_element_get_type = NULL;
static gst_type_fn fn_gst_caps_get_type = NULL;
static gst_type_fn fn_gst_webrtc_ice_get_type = NULL;
static gst_elem_iter_pads_fn fn_gst_element_iterate_sink_pads = NULL;
static gst_iter_next_fn fn_gst_iterator_next = NULL;
static gst_iter_free_fn fn_gst_iterator_free = NULL;
static gst_pad_get_caps_fn fn_gst_pad_get_current_caps = NULL;
static gst_caps_can_intersect_fn fn_gst_caps_can_intersect = NULL;
static gst_caps_copy_fn fn_gst_caps_copy = NULL;
static gst_caps_get_size_fn fn_gst_caps_get_size = NULL;
static gst_caps_get_struct_fn fn_gst_caps_get_structure = NULL;
static gst_struct_remove_field_fn fn_gst_structure_remove_field = NULL;
static gst_mini_obj_unref_fn fn_gst_mini_object_unref = NULL;
static g_type_class_ref_fn fn_g_type_class_ref = NULL;
static g_type_class_unref_fn fn_g_type_class_unref = NULL;
static g_type_name_fn fn_g_type_name = NULL;
static g_type_check_inst_is_a_fn fn_g_type_check_instance_is_a = NULL;
static g_signal_lookup_fn fn_g_signal_lookup = NULL;
static g_signal_add_hook_fn fn_g_signal_add_emission_hook = NULL;
static g_object_get_property_fn fn_g_object_get_property = NULL;
static g_object_get_data_fn fn_g_object_get_data = NULL;
static g_object_set_data_fn fn_g_object_set_data = NULL;
static g_object_unref_fn fn_g_object_unref = NULL;
static g_value_get_obj_fn fn_g_value_get_object = NULL;
static g_value_get_boxed_fn fn_g_value_get_boxed = NULL;
static g_value_set_boxed_fn fn_g_value_set_boxed = NULL;
static g_value_reset_fn fn_g_value_reset = NULL;

typedef struct {
    GstWebRTCICEClass *klass;
    ice_set_remote_creds_fn orig_set_remote_credentials;
    ice_add_candidate_fn orig_add_candidate;
} HookedIceClassEntry;

#define MAX_HOOKED_ICE_CLASSES 16
static pthread_mutex_t nimble_ice_hook_mutex = PTHREAD_MUTEX_INITIALIZER;
static HookedIceClassEntry nimble_hooked_ice_classes[MAX_HOOKED_ICE_CLASSES];
static size_t nimble_hooked_ice_class_count = 0;

static int nimble_hex_val(char c) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    return -1;
}

#define NIMBLE_MAX_ICE_TOKEN_LEN 512
#define NIMBLE_MAX_CANDIDATE_LEN 4096

static int nimble_is_allowed_ice_cred_char(char c) {
    return (c >= 'A' && c <= 'Z') ||
           (c >= 'a' && c <= 'z') ||
           (c >= '0' && c <= '9') ||
           c == '+' || c == '/' || c == '=' || c == '_' || c == '-';
}

static char *nimble_decode_nbl1_token(const char *in) {
    if (!in || strncmp(in, "NBL1/", 5) != 0) {
        return NULL;
    }
    const char *p = in + 5;
    size_t len = strnlen(p, NIMBLE_MAX_ICE_TOKEN_LEN + 1);
    if (len == 0 || len > NIMBLE_MAX_ICE_TOKEN_LEN) {
        return NULL;
    }
    char *out = (char *)malloc(len + 1);
    if (!out) {
        return NULL;
    }
    size_t w = 0;
    while (*p) {
        if (*p == '/' && p[1] && p[2]) {
            int hi = nimble_hex_val(p[1]);
            int lo = nimble_hex_val(p[2]);
            if (hi >= 0 && lo >= 0) {
                char decoded = (char)((hi << 4) | lo);
                if (nimble_is_allowed_ice_cred_char(decoded)) {
                    out[w++] = decoded;
                    p += 3;
                    continue;
                }
            }
        }
        if (!nimble_is_allowed_ice_cred_char(*p)) {
            free(out);
            return NULL;
        }
        out[w++] = *p++;
    }
    out[w] = '\0';
    return out;
}

static char *nimble_decode_candidate_ufrag(const char *candidate) {
    if (!candidate) {
        return NULL;
    }
    size_t cand_len = strnlen(candidate, NIMBLE_MAX_CANDIDATE_LEN + 1);
    if (cand_len == 0 || cand_len > NIMBLE_MAX_CANDIDATE_LEN) {
        return NULL;
    }
    const char *marker = strstr(candidate, " ufrag NBL1/");
    if (!marker) {
        return NULL;
    }
    const char *tok_start = marker + 7;
    const char *tok_end = tok_start;
    while (*tok_end && *tok_end != ' ' && *tok_end != '\r' && *tok_end != '\n') {
        tok_end++;
    }
    size_t tok_len = (size_t)(tok_end - tok_start);
    if (tok_len == 0 || tok_len > NIMBLE_MAX_ICE_TOKEN_LEN + 5) {
        return NULL;
    }
    char *tok = (char *)malloc(tok_len + 1);
    if (!tok) {
        return NULL;
    }
    memcpy(tok, tok_start, tok_len);
    tok[tok_len] = '\0';
    char *decoded = nimble_decode_nbl1_token(tok);
    free(tok);
    if (!decoded) {
        return NULL;
    }
    size_t prefix_len = (size_t)(tok_start - candidate);
    size_t dec_len = strlen(decoded);
    size_t suffix_len = strlen(tok_end);
    char *res = (char *)malloc(prefix_len + dec_len + suffix_len + 1);
    if (!res) {
        free(decoded);
        return NULL;
    }
    memcpy(res, candidate, prefix_len);
    memcpy(res + prefix_len, decoded, dec_len);
    memcpy(res + prefix_len + dec_len, tok_end, suffix_len + 1);
    free(decoded);
    return res;
}

static HookedIceClassEntry *nimble_find_ice_class_entry(GstWebRTCICEClass *klass) {
    for (size_t i = 0; i < nimble_hooked_ice_class_count; i++) {
        if (nimble_hooked_ice_classes[i].klass == klass) {
            return &nimble_hooked_ice_classes[i];
        }
    }
    return NULL;
}

static gboolean nimble_wrapped_set_remote_credentials(
    GstWebRTCICE *ice,
    GstWebRTCICEStream *stream,
    const gchar *ufrag,
    const gchar *pwd)
{
    GstWebRTCICEClass *klass =
        ice ? (GstWebRTCICEClass *)(((GTypeInstance *)ice)->g_class) : NULL;
    ice_set_remote_creds_fn orig = NULL;
    pthread_mutex_lock(&nimble_ice_hook_mutex);
    HookedIceClassEntry *entry = nimble_find_ice_class_entry(klass);
    if (entry) {
        orig = entry->orig_set_remote_credentials;
    }
    pthread_mutex_unlock(&nimble_ice_hook_mutex);
    if (!orig) {
        return FALSE;
    }
    char *dec_ufrag = nimble_decode_nbl1_token(ufrag);
    char *dec_pwd = nimble_decode_nbl1_token(pwd);
    gboolean ret = orig(ice, stream, dec_ufrag ? dec_ufrag : ufrag, dec_pwd ? dec_pwd : pwd);
    free(dec_ufrag);
    free(dec_pwd);
    return ret;
}

static void nimble_wrapped_add_candidate(
    GstWebRTCICE *ice,
    GstWebRTCICEStream *stream,
    const gchar *candidate,
    GstPromise *promise)
{
    GstWebRTCICEClass *klass =
        ice ? (GstWebRTCICEClass *)(((GTypeInstance *)ice)->g_class) : NULL;
    ice_add_candidate_fn orig = NULL;
    pthread_mutex_lock(&nimble_ice_hook_mutex);
    HookedIceClassEntry *entry = nimble_find_ice_class_entry(klass);
    if (entry) {
        orig = entry->orig_add_candidate;
    }
    pthread_mutex_unlock(&nimble_ice_hook_mutex);
    if (!orig) {
        return;
    }
    char *dec_cand = nimble_decode_candidate_ufrag(candidate);
    orig(ice, stream, dec_cand ? dec_cand : candidate, promise);
    free(dec_cand);
}

static void nimble_reconcile_sink_pad_codec_preferences(GstElement *webrtcbin) {
    if (!webrtcbin || !fn_gst_element_iterate_sink_pads || !fn_gst_iterator_next ||
        !fn_gst_iterator_free || !fn_gst_pad_get_current_caps || !fn_gst_caps_can_intersect ||
        !fn_gst_caps_copy || !fn_gst_caps_get_size || !fn_gst_caps_get_structure ||
        !fn_gst_structure_remove_field || !fn_gst_mini_object_unref ||
        !fn_gst_caps_get_type || !fn_g_object_get_property || !real_g_object_set_property ||
        !fn_g_value_init || !fn_g_value_unset || !fn_g_value_reset ||
        !fn_g_value_get_object || !fn_g_value_get_boxed || !fn_g_value_set_boxed ||
        !fn_g_object_unref) {
        return;
    }

    GstIterator *it = fn_gst_element_iterate_sink_pads(webrtcbin);
    if (!it) {
        return;
    }
    GType caps_type = fn_gst_caps_get_type();
    GValue item = G_VALUE_INIT;
    while (fn_gst_iterator_next(it, &item) == GST_ITERATOR_OK) {
        GstPad *pad = (GstPad *)fn_g_value_get_object(&item);
        if (pad) {
            GstCaps *pad_caps = fn_gst_pad_get_current_caps(pad);
            if (pad_caps) {
                GValue trans_val = G_VALUE_INIT;
                fn_g_value_init(&trans_val, G_TYPE_OBJECT);
                fn_g_object_get_property((GObject *)pad, "transceiver", &trans_val);
                GObject *trans = (GObject *)fn_g_value_get_object(&trans_val);
                if (trans) {
                    GValue prefs_val = G_VALUE_INIT;
                    fn_g_value_init(&prefs_val, caps_type);
                    fn_g_object_get_property(trans, "codec-preferences", &prefs_val);
                    GstCaps *prefs = (GstCaps *)fn_g_value_get_boxed(&prefs_val);
                    if (prefs && !fn_gst_caps_can_intersect(pad_caps, prefs)) {
                        GstCaps *cleaned = fn_gst_caps_copy(prefs);
                        if (cleaned) {
                            guint n = fn_gst_caps_get_size(cleaned);
                            for (guint i = 0; i < n; i++) {
                                GstStructure *st = fn_gst_caps_get_structure(cleaned, i);
                                if (st) {
                                    fn_gst_structure_remove_field(st, "a-msid");
                                }
                            }
                            if (fn_gst_caps_can_intersect(pad_caps, cleaned)) {
                                GValue new_prefs = G_VALUE_INIT;
                                fn_g_value_init(&new_prefs, caps_type);
                                fn_g_value_set_boxed(&new_prefs, cleaned);
                                real_g_object_set_property(trans, "codec-preferences", &new_prefs);
                                fn_g_value_unset(&new_prefs);
                            }
                            fn_gst_mini_object_unref((GstMiniObject *)cleaned);
                        }
                    }
                    fn_g_value_unset(&prefs_val);
                }
                fn_g_value_unset(&trans_val);
                fn_gst_mini_object_unref((GstMiniObject *)pad_caps);
            }
        }
        fn_g_value_reset(&item);
    }
    fn_g_value_unset(&item);
    fn_gst_iterator_free(it);
}

static void nimble_on_webrtcbin_create_sdp(
    GstElement *webrtcbin,
    GstStructure *options,
    GstPromise *promise,
    gpointer user_data)
{
    (void)options;
    (void)promise;
    (void)user_data;
    nimble_reconcile_sink_pad_codec_preferences(webrtcbin);
}

static void nimble_hook_webrtcbin(GstElement *elem) {
    if (!elem || !fn_g_type_name || !fn_g_object_get_property || !fn_g_value_init ||
        !fn_g_value_unset || !fn_g_value_get_object || !fn_gst_webrtc_ice_get_type ||
        !fn_g_type_check_instance_is_a) {
        return;
    }
    GType inst_type = ((GTypeInstance *)elem)->g_class
                          ? ((GTypeInstance *)elem)->g_class->g_type
                          : 0;
    const gchar *type_name = inst_type ? fn_g_type_name(inst_type) : NULL;
    if (!type_name || strcmp(type_name, "GstWebRTCBin") != 0) {
        return;
    }

    if (fn_g_object_get_data && fn_g_object_set_data && fn_signal_connect_data &&
        !fn_g_object_get_data((GObject *)elem, "nimble-webrtc-hooked")) {
        fn_g_object_set_data((GObject *)elem, "nimble-webrtc-hooked", (gpointer)(intptr_t)1);
        fn_signal_connect_data(
            elem,
            "create-offer",
            G_CALLBACK(nimble_on_webrtcbin_create_sdp),
            NULL,
            NULL,
            (GConnectFlags)0);
        fn_signal_connect_data(
            elem,
            "create-answer",
            G_CALLBACK(nimble_on_webrtcbin_create_sdp),
            NULL,
            NULL,
            (GConnectFlags)0);
    }

    GType ice_type = fn_gst_webrtc_ice_get_type();
    GValue ice_val = G_VALUE_INIT;
    fn_g_value_init(&ice_val, ice_type);
    fn_g_object_get_property((GObject *)elem, "ice-agent", &ice_val);
    GObject *ice = (GObject *)fn_g_value_get_object(&ice_val);
    if (ice && fn_g_type_check_instance_is_a((GTypeInstance *)ice, ice_type)) {
        GstWebRTCICEClass *klass = (GstWebRTCICEClass *)(((GTypeInstance *)ice)->g_class);
        if (klass) {
            pthread_mutex_lock(&nimble_ice_hook_mutex);
            if (!nimble_find_ice_class_entry(klass) &&
                nimble_hooked_ice_class_count < MAX_HOOKED_ICE_CLASSES) {
                HookedIceClassEntry *entry =
                    &nimble_hooked_ice_classes[nimble_hooked_ice_class_count++];
                entry->klass = klass;
                entry->orig_set_remote_credentials = klass->set_remote_credentials;
                entry->orig_add_candidate = klass->add_candidate;
                if (klass->set_remote_credentials &&
                    klass->set_remote_credentials != nimble_wrapped_set_remote_credentials) {
                    klass->set_remote_credentials = nimble_wrapped_set_remote_credentials;
                }
                if (klass->add_candidate &&
                    klass->add_candidate != nimble_wrapped_add_candidate) {
                    klass->add_candidate = nimble_wrapped_add_candidate;
                }
            }
            pthread_mutex_unlock(&nimble_ice_hook_mutex);
        }
    }
    fn_g_value_unset(&ice_val);
}

static gboolean nimble_on_bin_element_added_hook(
    GSignalInvocationHint *ihint,
    guint n_param_values,
    const GValue *param_values,
    gpointer data)
{
    (void)ihint;
    (void)data;
    if (n_param_values >= 2 && fn_g_value_get_object && fn_g_type_check_instance_is_a &&
        fn_gst_element_get_type) {
        GObject *child = (GObject *)fn_g_value_get_object(&param_values[1]);
        if (child &&
            fn_g_type_check_instance_is_a((GTypeInstance *)child, fn_gst_element_get_type())) {
            nimble_hook_webrtcbin((GstElement *)child);
        }
    }
    return TRUE;
}

static void nimble_install_webrtc_compat_hooks(void) {
    pthread_once(&gobj_syms_once, resolve_gobj_syms);

    fn_gst_is_initialized = (gst_is_initialized_fn)dlsym(RTLD_DEFAULT, "gst_is_initialized");
    fn_gst_init = (gst_init_fn)dlsym(RTLD_DEFAULT, "gst_init");
    fn_gst_bin_get_type = (gst_type_fn)dlsym(RTLD_DEFAULT, "gst_bin_get_type");
    fn_gst_element_get_type = (gst_type_fn)dlsym(RTLD_DEFAULT, "gst_element_get_type");
    fn_gst_caps_get_type = (gst_type_fn)dlsym(RTLD_DEFAULT, "gst_caps_get_type");
    fn_gst_webrtc_ice_get_type = (gst_type_fn)dlsym(RTLD_DEFAULT, "gst_webrtc_ice_get_type");
    fn_gst_element_iterate_sink_pads =
        (gst_elem_iter_pads_fn)dlsym(RTLD_DEFAULT, "gst_element_iterate_sink_pads");
    fn_gst_iterator_next = (gst_iter_next_fn)dlsym(RTLD_DEFAULT, "gst_iterator_next");
    fn_gst_iterator_free = (gst_iter_free_fn)dlsym(RTLD_DEFAULT, "gst_iterator_free");
    fn_gst_pad_get_current_caps =
        (gst_pad_get_caps_fn)dlsym(RTLD_DEFAULT, "gst_pad_get_current_caps");
    fn_gst_caps_can_intersect =
        (gst_caps_can_intersect_fn)dlsym(RTLD_DEFAULT, "gst_caps_can_intersect");
    fn_gst_caps_copy = (gst_caps_copy_fn)dlsym(RTLD_DEFAULT, "gst_caps_copy");
    fn_gst_caps_get_size = (gst_caps_get_size_fn)dlsym(RTLD_DEFAULT, "gst_caps_get_size");
    fn_gst_caps_get_structure =
        (gst_caps_get_struct_fn)dlsym(RTLD_DEFAULT, "gst_caps_get_structure");
    fn_gst_structure_remove_field =
        (gst_struct_remove_field_fn)dlsym(RTLD_DEFAULT, "gst_structure_remove_field");
    fn_gst_mini_object_unref =
        (gst_mini_obj_unref_fn)dlsym(RTLD_DEFAULT, "gst_mini_object_unref");
    fn_g_type_class_ref = (g_type_class_ref_fn)dlsym(RTLD_DEFAULT, "g_type_class_ref");
    fn_g_type_class_unref = (g_type_class_unref_fn)dlsym(RTLD_DEFAULT, "g_type_class_unref");
    fn_g_type_name = (g_type_name_fn)dlsym(RTLD_DEFAULT, "g_type_name");
    fn_g_type_check_instance_is_a =
        (g_type_check_inst_is_a_fn)dlsym(RTLD_DEFAULT, "g_type_check_instance_is_a");
    fn_g_signal_lookup = (g_signal_lookup_fn)dlsym(RTLD_DEFAULT, "g_signal_lookup");
    fn_g_signal_add_emission_hook =
        (g_signal_add_hook_fn)dlsym(RTLD_DEFAULT, "g_signal_add_emission_hook");
    fn_g_object_get_property =
        (g_object_get_property_fn)dlsym(RTLD_DEFAULT, "g_object_get_property");
    fn_g_object_get_data = (g_object_get_data_fn)dlsym(RTLD_DEFAULT, "g_object_get_data");
    fn_g_object_set_data = (g_object_set_data_fn)dlsym(RTLD_DEFAULT, "g_object_set_data");
    fn_g_object_unref = (g_object_unref_fn)dlsym(RTLD_DEFAULT, "g_object_unref");
    fn_g_value_get_object = (g_value_get_obj_fn)dlsym(RTLD_DEFAULT, "g_value_get_object");
    fn_g_value_get_boxed = (g_value_get_boxed_fn)dlsym(RTLD_DEFAULT, "g_value_get_boxed");
    fn_g_value_set_boxed = (g_value_set_boxed_fn)dlsym(RTLD_DEFAULT, "g_value_set_boxed");
    fn_g_value_reset = (g_value_reset_fn)dlsym(RTLD_DEFAULT, "g_value_reset");

    if (!fn_gst_is_initialized || !fn_gst_init || !fn_gst_bin_get_type ||
        !fn_g_type_class_ref || !fn_g_type_class_unref || !fn_g_signal_lookup ||
        !fn_g_signal_add_emission_hook) {
        return;
    }

    if (!fn_gst_is_initialized()) {
        fn_gst_init(NULL, NULL);
    }

    GType bin_type = fn_gst_bin_get_type();
    gpointer bin_class = fn_g_type_class_ref(bin_type);
    guint sig_id = fn_g_signal_lookup("element-added", bin_type);
    if (sig_id != 0) {
        fn_g_signal_add_emission_hook(sig_id, 0, nimble_on_bin_element_added_hook, NULL, NULL);
    }
    fn_g_type_class_unref(bin_class);
}
#endif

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

#ifdef NIMBLE_HAS_GST_WEBRTC
    nimble_install_webrtc_compat_hooks();
#endif
}
