// A client can drop an xdg role object, keep its wl_surface, and open it again.
#define _GNU_SOURCE
#include <sys/mman.h>
#include <unistd.h>
#include <assert.h>
#include <string.h>
#include "xdg-shell.h"

static struct wl_shm *shm;
static struct wl_compositor *compositor;
static struct xdg_wm_base *shell;
static void global(void *data, struct wl_registry *registry, uint32_t name, const char *interface, uint32_t version) {
    if (!strcmp(interface, "wl_shm"))
        shm = wl_registry_bind(registry, name, &wl_shm_interface, 1);
    if (!strcmp(interface, "wl_compositor"))
        compositor = wl_registry_bind(registry, name, &wl_compositor_interface, 1);
    if (!strcmp(interface, "xdg_wm_base"))
        shell = wl_registry_bind(registry, name, &xdg_wm_base_interface, 1);
}
static void remove_global(void *data, struct wl_registry *registry, uint32_t name) {}
static const struct wl_registry_listener listener = {global, remove_global};
static void configure(void *data, struct xdg_surface *surface, uint32_t serial) {
    xdg_surface_ack_configure(surface, serial);
}
static const struct xdg_surface_listener configured = {configure};

int main(void) {
    struct wl_display *d = wl_display_connect(NULL);
    assert(d);
    struct wl_registry *registry = wl_display_get_registry(d);
    wl_registry_add_listener(registry, &listener, NULL);
    assert(wl_display_roundtrip(d) >= 0 && compositor && shell);
    // A legacy cursor can change its hotspot via nonzero attach offsets.
    // Forwarding these verbatim disconnects the entire desktop on v5+ hosts.
    int fd = memfd_create("offset-test", MFD_CLOEXEC);
    assert(shm && fd >= 0 && ftruncate(fd, 4096) == 0);
    struct wl_shm_pool *pool = wl_shm_create_pool(shm, fd, 4096);
    struct wl_buffer *buffer = wl_shm_pool_create_buffer(pool, 0, 32, 32, 128, WL_SHM_FORMAT_ARGB8888);
    struct wl_surface *cursor = wl_compositor_create_surface(compositor);
    wl_surface_attach(cursor, buffer, -3, 7);
    wl_surface_commit(cursor);
    assert(wl_display_roundtrip(d) >= 0);
    wl_surface_destroy(cursor);
    wl_buffer_destroy(buffer);
    wl_shm_pool_destroy(pool);
    close(fd);
    struct wl_surface *surface = wl_compositor_create_surface(compositor);
    for (int i = 0; i < 5; ++i) {
        struct xdg_surface *xdg = xdg_wm_base_get_xdg_surface(shell, surface);
        xdg_surface_add_listener(xdg, &configured, NULL);
        struct xdg_toplevel *top = xdg_surface_get_toplevel(xdg);
        xdg_toplevel_set_app_id(top, "reopen-test");
        wl_surface_commit(surface);
        assert(wl_display_roundtrip(d) >= 0);
        // Tooltips also keep their wl_surface while replacing a popup.
        struct wl_surface *child = wl_compositor_create_surface(compositor);
        struct xdg_positioner *positioner = xdg_wm_base_create_positioner(shell);
        xdg_positioner_set_size(positioner, 32, 24);
        xdg_positioner_set_anchor_rect(positioner, 0, 0, 1, 1);
        for (int j = 0; j < 2; ++j) {
            struct xdg_surface *menu = xdg_wm_base_get_xdg_surface(shell, child);
            xdg_surface_add_listener(menu, &configured, NULL);
            struct xdg_popup *popup = xdg_surface_get_popup(menu, xdg, positioner);
            wl_surface_commit(child);
            assert(wl_display_roundtrip(d) >= 0);
            xdg_popup_destroy(popup);
            xdg_surface_destroy(menu);
        }
        xdg_positioner_destroy(positioner);
        wl_surface_destroy(child);
        xdg_toplevel_destroy(top);
        xdg_surface_destroy(xdg);
    }
    wl_surface_destroy(surface);
    assert(wl_display_roundtrip(d) >= 0);
    wl_display_disconnect(d);
}
