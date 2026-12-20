// A pending acquire must not stall other clients or retire the buffer early.
#include <assert.h>
#include <fcntl.h>
#include <gbm.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>
#include <xf86drm.h>
#include "xdg-shell.h"
#include "linux-dmabuf-v1.h"
#include "linux-drm-syncobj-v1.h"

#include "ext-idle-notify-v1.h"
#include "idle-inhibit-unstable-v1.h"

static struct wl_seat *seat;
static struct ext_idle_notifier_v1 *notifier;
static struct zwp_idle_inhibit_manager_v1 *inhibit;
static int idle;
static void idled(void *data, struct ext_idle_notification_v1 *n) { idle = 1; }
static void resumed(void *data, struct ext_idle_notification_v1 *n) { idle = 0; }
static const struct ext_idle_notification_v1_listener idle_events = {idled, resumed};

static struct wl_compositor *compositor;
static struct xdg_wm_base *shell;
static struct zwp_linux_dmabuf_v1 *dma;
static struct wp_linux_drm_syncobj_manager_v1 *manager;
static void global(void *data, struct wl_registry *r, uint32_t name, const char *type, uint32_t version) {
#define BIND(var, iface, v) if (!strcmp(type, #iface) && version >= v) var = wl_registry_bind(r, name, &iface##_interface, v)
    BIND(seat, wl_seat, 1);
    BIND(notifier, ext_idle_notifier_v1, 1);
    BIND(inhibit, zwp_idle_inhibit_manager_v1, 1);
    BIND(compositor, wl_compositor, 4);
    BIND(shell, xdg_wm_base, 1);
    BIND(dma, zwp_linux_dmabuf_v1, 3);
    BIND(manager, wp_linux_drm_syncobj_manager_v1, 1);
}
static const struct wl_registry_listener globals = {.global = global};
static void configure(void *data, struct xdg_surface *s, uint32_t serial) {
    xdg_surface_ack_configure(s, serial);
}
static const struct xdg_surface_listener configured = {configure};
static int shown;
static void done(void *data, struct wl_callback *cb, uint32_t time) {
    shown++;
    wl_callback_destroy(cb);
}
static const struct wl_callback_listener frame = {done};

int main(void) {
    struct wl_display *d = wl_display_connect(NULL);
    assert(d);
    wl_registry_add_listener(wl_display_get_registry(d), &globals, NULL);
    assert(wl_display_roundtrip(d) >= 0 && compositor && shell && dma && manager);
    struct wl_surface *s = wl_compositor_create_surface(compositor);
    struct xdg_surface *x = xdg_wm_base_get_xdg_surface(shell, s);
    xdg_surface_add_listener(x, &configured, NULL);
    xdg_surface_get_toplevel(x);
    wl_surface_commit(s);
    assert(wl_display_roundtrip(d) >= 0);

    int fd = open("/dev/dri/renderD128", O_RDWR | O_CLOEXEC), timeline_fd;
    uint32_t handle;
    assert(fd >= 0 && !drmSyncobjCreate(fd, 0, &handle));
    assert(!drmSyncobjHandleToFD(fd, handle, &timeline_fd));
    struct gbm_device *gpu = gbm_create_device(fd);
    assert(gpu);
    struct gbm_bo *bo = gbm_bo_create(gpu, 128, 128, GBM_FORMAT_XRGB8888, GBM_BO_USE_RENDERING | GBM_BO_USE_LINEAR);
    assert(bo);
    struct zwp_linux_buffer_params_v1 *params = zwp_linux_dmabuf_v1_create_params(dma);
    uint64_t mod = gbm_bo_get_modifier(bo);
    int plane = gbm_bo_get_fd(bo);
    zwp_linux_buffer_params_v1_add(params, plane, 0, 0, gbm_bo_get_stride(bo), mod >> 32, mod);
    close(plane);
    struct wl_buffer *buffer = zwp_linux_buffer_params_v1_create_immed(params, 128, 128, GBM_FORMAT_XRGB8888, 0);
    struct wp_linux_drm_syncobj_surface_v1 *sync_surface = wp_linux_drm_syncobj_manager_v1_get_surface(manager, s);
    struct wp_linux_drm_syncobj_timeline_v1 *timeline = wp_linux_drm_syncobj_manager_v1_import_timeline(manager, timeline_fd);
    close(timeline_fd);
    wp_linux_drm_syncobj_surface_v1_set_acquire_point(sync_surface, timeline, 0, 1);
    wp_linux_drm_syncobj_surface_v1_set_release_point(sync_surface, timeline, 0, 2);
    wl_surface_attach(s, buffer, 0, 0);
    wl_surface_damage_buffer(s, 0, 0, 128, 128);
    wl_callback_add_listener(wl_surface_frame(s), &frame, NULL);
    wl_surface_commit(s);
    assert(wl_display_roundtrip(d) >= 0);
    struct wl_display *other = wl_display_connect(NULL);
    assert(other && wl_display_roundtrip(other) >= 0);
    usleep(100000);
    uint64_t point = 1, current;
    assert(wl_display_roundtrip(d) >= 0 && !shown);
    assert(!drmSyncobjQuery(fd, &handle, &current, 1) && current == 0);
    assert(!drmSyncobjTimelineSignal(fd, &handle, &point, 1));
    while (!shown) assert(wl_display_dispatch(d) >= 0);
    assert(seat && notifier && inhibit);
    struct zwp_idle_inhibitor_v1 *guard = zwp_idle_inhibit_manager_v1_create_inhibitor(inhibit, s);
    struct ext_idle_notification_v1 *watch = ext_idle_notifier_v1_get_idle_notification(notifier, 80, seat);
    ext_idle_notification_v1_add_listener(watch, &idle_events, NULL);
    assert(wl_display_roundtrip(d) >= 0);
    usleep(200000);
    assert(wl_display_roundtrip(d) >= 0 && !idle);
    // Unmapping the inhibited surface must allow idle even with the guard alive.
    wl_surface_attach(s, NULL, 0, 0);
    wl_surface_commit(s);
    assert(wl_display_roundtrip(d) >= 0);
    for (int i = 0; i < 200; ++i) {
        assert(!drmSyncobjQuery(fd, &handle, &current, 1));
        if (current == 2) break;
        usleep(10000);
    }
    assert(current == 2);
    while (!idle) assert(wl_display_dispatch(d) >= 0);
    zwp_idle_inhibitor_v1_destroy(guard);
    puts("PASS: idle inhibition ends on unmap");
    puts("PASS: blocked acquire, independent client, frame and release");
    wl_display_disconnect(other);
    wl_display_disconnect(d);
    gbm_bo_destroy(bo);
    gbm_device_destroy(gpu);
    drmSyncobjDestroy(fd, handle);
    close(fd);
}
