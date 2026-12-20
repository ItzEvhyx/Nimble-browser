/*
 * Phase 11 sanitizer test harness for Nimble's Linux C WebKitGTK WebExtension
 * (`src-tauri/webext/procname.c`).
 *
 * Compiled and executed under:
 *   1. AddressSanitizer + UndefinedBehaviorSanitizer + LeakSanitizer
 *      (`-fsanitize=address,undefined -fno-sanitize-recover=all`)
 *   2. ThreadSanitizer (`-fsanitize=thread`)
 *
 * Includes `src-tauri/webext/procname.c` directly so tests exercise the exact
 * production C implementation without weakening production linker/compiler
 * hardening flags in `src-tauri/build.rs`.
 */

#include <assert.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "../../src-tauri/webext/procname.c"

/* -------------------------------------------------------------------------
 * 1. NBL1 ICE token decoder boundary & memory-safety tests
 * ------------------------------------------------------------------------- */
static void test_decode_nbl1_token(void) {
    /* NULL, empty, missing prefix, empty payload rejected cleanly. */
    assert(nimble_decode_nbl1_token(NULL) == NULL);
    assert(nimble_decode_nbl1_token("") == NULL);
    assert(nimble_decode_nbl1_token("plain-ufrag") == NULL);
    assert(nimble_decode_nbl1_token("NBL1/") == NULL);

    /* Valid ordinary and hex-escaped tokens decode accurately. */
    char *dec = nimble_decode_nbl1_token("NBL1/abc/2ddef/5f123/3d");
    assert(dec != NULL);
    assert(strcmp(dec, "abc-def_123=") == 0);
    free(dec);

    dec = nimble_decode_nbl1_token("NBL1/A+B/2fC=D-E_9");
    assert(dec != NULL);
    assert(strcmp(dec, "A+B/C=D-E_9") == 0);
    free(dec);

    /* Truncated / non-hex / disallowed decoded char (LF /0a, NUL /00, space /20) behavior. */
    assert(nimble_decode_nbl1_token("NBL1/abc\r\ndef") == NULL);
    assert(nimble_decode_nbl1_token("NBL1/abc def") == NULL);
    assert(nimble_decode_nbl1_token("NBL1/abc;def") == NULL);

    /* Escaped LF (/0a) does NOT decode to LF; falls back to '/' which is allowed,
     * followed by '0', 'a' — verifying no control characters ever appear in output. */
    dec = nimble_decode_nbl1_token("NBL1/foo/0abar");
    assert(dec != NULL);
    assert(strchr(dec, '\n') == NULL);
    assert(strcmp(dec, "foo/0abar") == 0);
    free(dec);

    /* Exact NIMBLE_MAX_ICE_TOKEN_LEN (512) accepted; 513 rejected. */
    char exact[5 + NIMBLE_MAX_ICE_TOKEN_LEN + 1];
    memcpy(exact, "NBL1/", 5);
    memset(exact + 5, 'A', NIMBLE_MAX_ICE_TOKEN_LEN);
    exact[5 + NIMBLE_MAX_ICE_TOKEN_LEN] = '\0';
    dec = nimble_decode_nbl1_token(exact);
    assert(dec != NULL);
    assert(strlen(dec) == NIMBLE_MAX_ICE_TOKEN_LEN);
    free(dec);

    char over[5 + NIMBLE_MAX_ICE_TOKEN_LEN + 2];
    memcpy(over, "NBL1/", 5);
    memset(over + 5, 'A', NIMBLE_MAX_ICE_TOKEN_LEN + 1);
    over[5 + NIMBLE_MAX_ICE_TOKEN_LEN + 1] = '\0';
    assert(nimble_decode_nbl1_token(over) == NULL);
}

/* -------------------------------------------------------------------------
 * 2. SDP candidate ufrag decoder boundary & allocation tests
 * ------------------------------------------------------------------------- */
static void test_decode_candidate_ufrag(void) {
    assert(nimble_decode_candidate_ufrag(NULL) == NULL);
    assert(nimble_decode_candidate_ufrag("") == NULL);
    assert(nimble_decode_candidate_ufrag("candidate:1 1 UDP 2122252543 192.0.2.1 54400 typ host") == NULL);

    /* Valid candidate with NBL1/ ufrag in middle and trailing CRLF preserved. */
    const char *cand =
        "candidate:1 1 UDP 2122252543 192.0.2.1 54400 typ host ufrag NBL1/u/2df/3d generation 0\r\n";
    char *res = nimble_decode_candidate_ufrag(cand);
    assert(res != NULL);
    assert(strcmp(
        res,
        "candidate:1 1 UDP 2122252543 192.0.2.1 54400 typ host ufrag u-f= generation 0\r\n") == 0);
    free(res);

    /* Invalid character inside token fails closed (returns NULL without leaking). */
    assert(nimble_decode_candidate_ufrag("candidate:1 ufrag NBL1/bad;tok generation 0") == NULL);

    /* Exact NIMBLE_MAX_CANDIDATE_LEN (4096) accepted; 4097 rejected. */
    const char *tail = " ufrag NBL1/ok/2d1";
    size_t tail_len = strlen(tail);
    char exact_cand[NIMBLE_MAX_CANDIDATE_LEN + 1];
    memset(exact_cand, 'x', NIMBLE_MAX_CANDIDATE_LEN - tail_len);
    memcpy(exact_cand + NIMBLE_MAX_CANDIDATE_LEN - tail_len, tail, tail_len);
    exact_cand[NIMBLE_MAX_CANDIDATE_LEN] = '\0';
    res = nimble_decode_candidate_ufrag(exact_cand);
    assert(res != NULL);
    assert(strstr(res, " ufrag ok-1") != NULL);
    free(res);

    char over_cand[NIMBLE_MAX_CANDIDATE_LEN + 2];
    memset(over_cand, 'x', NIMBLE_MAX_CANDIDATE_LEN + 1 - tail_len);
    memcpy(over_cand + NIMBLE_MAX_CANDIDATE_LEN + 1 - tail_len, tail, tail_len);
    over_cand[NIMBLE_MAX_CANDIDATE_LEN + 1] = '\0';
    assert(nimble_decode_candidate_ufrag(over_cand) == NULL);
}

/* -------------------------------------------------------------------------
 * 3. /proc memory parser tests on synthetic temp file
 * ------------------------------------------------------------------------- */
static void test_read_proc_kb_field(void) {
    char tmpl[] = "/tmp/nimble-proc-san-XXXXXX";
    int fd = mkstemp(tmpl);
    assert(fd >= 0);

    const char *sample =
        "00400000-7fff0000 ---p 00000000 00:00 0 [rollup]\n"
        "Rss:               12345 kB\n"
        "Pss:                6789 kB\n"
        "VmRSS:              9876 kB\n";
    ssize_t written = write(fd, sample, strlen(sample));
    assert(written == (ssize_t)strlen(sample));
    close(fd);

    assert(nimble_read_proc_kb_field(tmpl, "Pss:") == 6789ULL);
    assert(nimble_read_proc_kb_field(tmpl, "VmRSS:") == 9876ULL);
    assert(nimble_read_proc_kb_field(tmpl, "MissingField:") == 0ULL);
    assert(nimble_read_proc_kb_field("/tmp/nimble-nonexistent-proc-file-0000", "Pss:") == 0ULL);

    unlink(tmpl);
}

/* -------------------------------------------------------------------------
 * 4. Media Range header hook tests using mock request/header callbacks
 * ------------------------------------------------------------------------- */
typedef struct {
    const char *uri;
    const char *method;
    const char *range;
    const char *sec_fetch_dest;
    const char *icy;
    int appended_range;
    char appended_value[64];
} MockRequest;

static const gchar *mock_get_uri(WebKitURIRequest *req) {
    return ((MockRequest *)req)->uri;
}
static const gchar *mock_get_method(WebKitURIRequest *req) {
    return ((MockRequest *)req)->method;
}
static SoupMessageHeaders *mock_get_headers(WebKitURIRequest *req) {
    return (SoupMessageHeaders *)req;
}
static const char *mock_headers_get_one(SoupMessageHeaders *hdrs, const char *name) {
    MockRequest *m = (MockRequest *)hdrs;
    if (strcmp(name, "Range") == 0) return m->range;
    if (strcmp(name, "Sec-Fetch-Dest") == 0) return m->sec_fetch_dest;
    if (strcmp(name, "Icy-Metadata") == 0) return m->icy;
    return NULL;
}
static void mock_headers_append(SoupMessageHeaders *hdrs, const char *name, const char *value) {
    MockRequest *m = (MockRequest *)hdrs;
    if (strcmp(name, "Range") == 0) {
        m->appended_range++;
        snprintf(m->appended_value, sizeof(m->appended_value), "%s", value);
    }
}

static void test_on_send_request_hook(void) {
    fn_get_uri = mock_get_uri;
    fn_get_method = mock_get_method;
    fn_get_headers = mock_get_headers;
    fn_headers_get_one = mock_headers_get_one;
    fn_headers_append = mock_headers_append;

    /* NULL request handled safely. */
    assert(nimble_on_send_request(NULL, NULL, NULL, NULL) == FALSE);

    /* Video GET without Range receives Range: bytes=0-. */
    MockRequest video = {"https://media.example.org/v.mp4", "GET", NULL, "video", NULL, 0, ""};
    assert(nimble_on_send_request(NULL, (WebKitURIRequest *)&video, NULL, NULL) == FALSE);
    assert(video.appended_range == 1);
    assert(strcmp(video.appended_value, "bytes=0-") == 0);

    /* Existing Range header is preserved untouched. */
    MockRequest ranged = {"https://media.example.org/v.mp4", "GET", "bytes=100-200", "video", NULL, 0, ""};
    nimble_on_send_request(NULL, (WebKitURIRequest *)&ranged, NULL, NULL);
    assert(ranged.appended_range == 0);

    /* Non-GET method and non-HTTP scheme are ignored. */
    MockRequest post = {"https://media.example.org/v.mp4", "POST", NULL, "video", NULL, 0, ""};
    nimble_on_send_request(NULL, (WebKitURIRequest *)&post, NULL, NULL);
    assert(post.appended_range == 0);

    MockRequest blob = {"blob:https://media.example.org/id", "GET", NULL, "video", NULL, 0, ""};
    nimble_on_send_request(NULL, (WebKitURIRequest *)&blob, NULL, NULL);
    assert(blob.appended_range == 0);

    /* Non-media document GET is untouched. */
    MockRequest doc = {"https://example.org/index.html", "GET", NULL, "document", NULL, 0, ""};
    nimble_on_send_request(NULL, (WebKitURIRequest *)&doc, NULL, NULL);
    assert(doc.appended_range == 0);
}

/* -------------------------------------------------------------------------
 * 5. Multi-threaded mutex & atomic stress test (exercises TSan + ASan)
 * ------------------------------------------------------------------------- */
#ifdef NIMBLE_HAS_GST_WEBRTC
static int mock_creds_calls = 0;
static int mock_cand_calls = 0;

static gboolean mock_orig_set_remote_credentials(
    GstWebRTCICE *ice,
    GstWebRTCICEStream *stream,
    const gchar *ufrag,
    const gchar *pwd)
{
    (void)ice;
    (void)stream;
    assert(ufrag != NULL && strcmp(ufrag, "u-frag=1") == 0);
    assert(pwd != NULL && strcmp(pwd, "p_wd-2==") == 0);
    __atomic_fetch_add(&mock_creds_calls, 1, __ATOMIC_RELAXED);
    return TRUE;
}

static void mock_orig_add_candidate(
    GstWebRTCICE *ice,
    GstWebRTCICEStream *stream,
    const gchar *candidate,
    GstPromise *promise)
{
    (void)ice;
    (void)stream;
    (void)promise;
    assert(candidate != NULL);
    assert(strstr(candidate, " ufrag u-frag=1 generation 0") != NULL);
    __atomic_fetch_add(&mock_cand_calls, 1, __ATOMIC_RELAXED);
}

typedef struct {
    GstWebRTCICE *ice;
    int iterations;
} WorkerArgs;

static void *ice_worker_thread(void *arg) {
    WorkerArgs *w = (WorkerArgs *)arg;
    for (int i = 0; i < w->iterations; i++) {
        gboolean ok = nimble_wrapped_set_remote_credentials(
            w->ice, NULL, "NBL1/u/2dfrag/3d1", "NBL1/p/5fwd/2d2/3d/3d");
        assert(ok == TRUE);
        nimble_wrapped_add_candidate(
            w->ice,
            NULL,
            "candidate:1 1 UDP 2122252543 192.0.2.1 54400 typ host ufrag NBL1/u/2dfrag/3d1 generation 0",
            NULL);
        __atomic_fetch_add(&nimble_live_web_pages, 1, __ATOMIC_RELAXED);
        nimble_on_page_finalized(NULL, NULL);
    }
    return NULL;
}

static void test_multithreaded_ice_hooks_and_atomics(void) {
    GstWebRTCICEClass mock_class;
    memset(&mock_class, 0, sizeof(mock_class));

    GTypeInstance mock_inst;
    mock_inst.g_class = (GTypeClass *)&mock_class;

    pthread_mutex_lock(&nimble_ice_hook_mutex);
    nimble_hooked_ice_class_count = 1;
    nimble_hooked_ice_classes[0].klass = &mock_class;
    nimble_hooked_ice_classes[0].orig_set_remote_credentials = mock_orig_set_remote_credentials;
    nimble_hooked_ice_classes[0].orig_add_candidate = mock_orig_add_candidate;
    pthread_mutex_unlock(&nimble_ice_hook_mutex);

    const int n_threads = 8;
    const int iters = 200;
    pthread_t threads[8];
    WorkerArgs args = {(GstWebRTCICE *)&mock_inst, iters};

    for (int i = 0; i < n_threads; i++) {
        assert(pthread_create(&threads[i], NULL, ice_worker_thread, &args) == 0);
    }
    for (int i = 0; i < n_threads; i++) {
        assert(pthread_join(threads[i], NULL) == 0);
    }

    assert(__atomic_load_n(&mock_creds_calls, __ATOMIC_RELAXED) == n_threads * iters);
    assert(__atomic_load_n(&mock_cand_calls, __ATOMIC_RELAXED) == n_threads * iters);
    assert(__atomic_load_n(&nimble_live_web_pages, __ATOMIC_RELAXED) >= 0);

    pthread_mutex_lock(&nimble_ice_hook_mutex);
    nimble_hooked_ice_class_count = 0;
    pthread_mutex_unlock(&nimble_ice_hook_mutex);
}
#endif

int main(void) {
    test_decode_nbl1_token();
    test_decode_candidate_ufrag();
    test_read_proc_kb_field();
    test_on_send_request_hook();
#ifdef NIMBLE_HAS_GST_WEBRTC
    test_multithreaded_ice_hooks_and_atomics();
#endif
    printf("procname sanitizer harness: all C checks passed\n");
    return 0;
}
