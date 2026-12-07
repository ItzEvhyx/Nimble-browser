#define _GNU_SOURCE
#include <dlfcn.h>
#include <string.h>
#include <sys/prctl.h>
#include <webkit2/webkit-web-extension.h>

/*
 * Loaded via LD_PRELOAD into WebKit helper subprocesses (WebKitWebProcess,
 * WebKitNetworkProcess, WebKitGPUProcess) and also registered as a WebKitGTK
 * WebExtension (for sandboxed environments where LD_PRELOAD is stripped).
 * Renames /proc/<pid>/comm to "nimble" so Linux process monitors group all
 * browser helpers under "nimble", and sets GLib's application name to "Nimble"
 * so PipeWire/PulseAudio audio streams appear cleanly under "Nimble".
 */
__attribute__((constructor))
static void nimble_procname_ctor(void) {
    char current[16] = {0};
    if (prctl(PR_GET_NAME, current, 0, 0, 0) == 0 && strncmp(current, "WebKit", 6) == 0) {
        prctl(PR_SET_NAME, "nimble", 0, 0, 0);
    }
}

G_MODULE_EXPORT void webkit_web_extension_initialize(WebKitWebExtension *extension) {
    (void)extension;
    prctl(PR_SET_NAME, "nimble", 0, 0, 0);

    typedef void (*set_app_name_fn)(const char *);
    set_app_name_fn set_app_name = (set_app_name_fn)dlsym(RTLD_DEFAULT, "g_set_application_name");
    if (set_app_name != NULL) {
        set_app_name("Nimble");
    }
}
