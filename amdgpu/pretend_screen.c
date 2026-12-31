/*
 * The screen of the card made only of memory. What it is told to show is copied, a few times per second,
 * to the memory of the screen that the bootloader left, so it is really seen. If it is smaller, only the
 * corner is, and if it is larger, the rest stays black.
 */
#include "program.h"

#include <sys/systm.h>

#include <drm/drm_atomic.h>
#include <drm/drm_atomic_helper.h>
#include <drm/drm_connector.h>
#include <drm/drm_crtc.h>
#include <drm/drm_device.h>
#include <drm/drm_edid.h>
#include <drm/drm_encoder.h>
#include <drm/drm_fourcc.h>
#include <drm/drm_framebuffer.h>
#include <drm/drm_gem.h>
#include <drm/drm_gem_framebuffer_helper.h>
#include <drm/drm_mode_config.h>
#include <drm/drm_modes.h>
#include <drm/drm_plane.h>
#include <drm/drm_probe_helper.h>
#include <linux/delay.h>
#include <linux/iosys-map.h>
#include <linux/kthread.h>

#include "host.h"

extern const struct host *host;

#define MOST_WIDTH 4096
#define MOST_HEIGHT 4096

static struct drm_plane plane;
static struct drm_crtc crtc;
static struct drm_encoder encoder;
static struct drm_connector connector;

/* What is being shown. */
static struct rwlock lock = RWLOCK_INITIALIZER("shown");
static struct drm_framebuffer *shown;
static struct iosys_map map;

static void
show(struct drm_framebuffer *fb)
{
	struct iosys_map new;

	if (fb != NULL && drm_gem_vmap(fb->obj[0], &new) != 0)
		return;
	if (fb != NULL)
		drm_framebuffer_get(fb);
	rw_enter_write(&lock);
	if (shown != NULL) {
		drm_gem_vunmap(shown->obj[0], &map);
		drm_framebuffer_put(shown);
	}
	shown = fb;
	map = new;
	rw_exit_write(&lock);
}

/* The one who looks at the screen. */
static int
look(void *nothing)
{
	unsigned long pitch = host->screen_pitch, pages = atop(round_page(host->screen_size));
	unsigned long height = host->screen_size / pitch, i;
	unsigned long long start = host->reserve(pages);
	char *screen;

	for (i = 0; i < pages; i++) {
		if (!host->map(start + ptoa(i), trunc_page(host->screen) + ptoa(i),
		    HOST_WRITE | HOST_WRITE_COMBINING))
			return ENOMEM;
	}
	screen = (char *)start + (host->screen & PAGE_MASK);
	for (;;) {
		rw_enter_read(&lock);
		for (i = 0; i < height; i++) {
			unsigned long size = 0;

			if (shown != NULL && i < shown->height)
				size = min(pitch, shown->width * 4);
			memcpy(screen + i * pitch, (char *)map.vaddr + i * (shown ? shown->pitches[0] : 0),
			    size);
			memset(screen + i * pitch + size, 0, pitch - size);
		}
		rw_exit_read(&lock);
		tsleep_nsec(&lock, 0, "look", MSEC_TO_NSEC(30));
	}
}

/* ---- The pieces that DRM asks for ---- */

static int
check_plane(struct drm_plane *plane, struct drm_atomic_state *state)
{
	struct drm_plane_state *new = drm_atomic_get_new_plane_state(state, plane);
	struct drm_crtc_state *of_crtc = NULL;

	if (new->crtc != NULL)
		of_crtc = drm_atomic_get_new_crtc_state(state, new->crtc);
	return drm_atomic_helper_check_plane_state(new, of_crtc, DRM_PLANE_NO_SCALING,
	    DRM_PLANE_NO_SCALING, false, false);
}

static void
update_plane(struct drm_plane *plane, struct drm_atomic_state *state)
{
	show(drm_atomic_get_new_plane_state(state, plane)->fb);
}

static const struct drm_plane_helper_funcs plane_helpers = {
	.atomic_check = check_plane,
	.atomic_update = update_plane,
};

static const struct drm_plane_funcs plane_functions = {
	.update_plane = drm_atomic_helper_update_plane,
	.disable_plane = drm_atomic_helper_disable_plane,
	.destroy = drm_plane_cleanup,
	.reset = drm_atomic_helper_plane_reset,
	.atomic_duplicate_state = drm_atomic_helper_plane_duplicate_state,
	.atomic_destroy_state = drm_atomic_helper_plane_destroy_state,
};

static void
turn_on(struct drm_crtc *crtc, struct drm_atomic_state *state)
{
	printf("driver: the pretend screen is %dx%d\n", crtc->state->mode.hdisplay,
	    crtc->state->mode.vdisplay);
}

static void
turn_off(struct drm_crtc *crtc, struct drm_atomic_state *state)
{
}

static const struct drm_crtc_helper_funcs crtc_helpers = {
	.atomic_enable = turn_on,
	.atomic_disable = turn_off,
};

static const struct drm_crtc_funcs crtc_functions = {
	.set_config = drm_atomic_helper_set_config,
	.page_flip = drm_atomic_helper_page_flip,
	.destroy = drm_crtc_cleanup,
	.reset = drm_atomic_helper_crtc_reset,
	.atomic_duplicate_state = drm_atomic_helper_crtc_duplicate_state,
	.atomic_destroy_state = drm_atomic_helper_crtc_destroy_state,
};

static const struct drm_encoder_funcs encoder_functions = {
	.destroy = drm_encoder_cleanup,
};

static int
get_modes(struct drm_connector *connector)
{
	int count = drm_add_modes_noedid(connector, 1920, 1200);

	drm_set_preferred_mode(connector, 1024, 768);
	return count;
}

static const struct drm_connector_helper_funcs connector_helpers = {
	.get_modes = get_modes,
};

static const struct drm_connector_funcs connector_functions = {
	.fill_modes = drm_helper_probe_single_connector_modes,
	.destroy = drm_connector_cleanup,
	.reset = drm_atomic_helper_connector_reset,
	.atomic_duplicate_state = drm_atomic_helper_connector_duplicate_state,
	.atomic_destroy_state = drm_atomic_helper_connector_destroy_state,
};

static const struct drm_mode_config_funcs config_functions = {
	.fb_create = drm_gem_fb_create,
	.atomic_check = drm_atomic_helper_check,
	.atomic_commit = drm_atomic_helper_commit,
};

/* Before the card is registered. */
int
pretend_screen(struct drm_device *dev)
{
	static const u32 formats[] = { DRM_FORMAT_XRGB8888 };
	int error;

	if (host->screen_pitch == 0)
		return -ENODEV;
	error = drmm_mode_config_init(dev);
	if (error)
		return error;
	dev->mode_config.max_width = MOST_WIDTH;
	dev->mode_config.max_height = MOST_HEIGHT;
	dev->mode_config.funcs = &config_functions;

	error = drm_universal_plane_init(dev, &plane, 1, &plane_functions, formats, nitems(formats),
	    NULL, DRM_PLANE_TYPE_PRIMARY, NULL);
	if (error)
		return error;
	drm_plane_helper_add(&plane, &plane_helpers);
	error = drm_crtc_init_with_planes(dev, &crtc, &plane, NULL, &crtc_functions, NULL);
	if (error)
		return error;
	drm_crtc_helper_add(&crtc, &crtc_helpers);
	encoder.possible_crtcs = drm_crtc_mask(&crtc);
	error = drm_encoder_init(dev, &encoder, &encoder_functions, DRM_MODE_ENCODER_VIRTUAL, NULL);
	if (error)
		return error;
	error = drm_connector_init(dev, &connector, &connector_functions, DRM_MODE_CONNECTOR_VIRTUAL);
	if (error)
		return error;
	drm_connector_helper_add(&connector, &connector_helpers);
	error = drm_connector_attach_encoder(&connector, &encoder);
	if (error)
		return error;
	drm_mode_config_reset(dev);
	return IS_ERR(kthread_run(look, NULL, "look")) ? -ENOMEM : 0;
}
