/*
 * The screen, when it is of the driver: which sizes it has, and the memory from which the card shows it.
 * It is used from inside, as the console of Linux does (`drm_client`), and the kernel of windrost draws
 * there. All the screens show the same.
 */
#include "program.h"

#include <sys/systm.h>

#include <drm/drm_client.h>
#include <drm/drm_connector.h>
#include <drm/drm_crtc.h>
#include <drm/drm_device.h>
#include <drm/drm_drv.h>
#include <drm/drm_fourcc.h>
#include <drm/drm_file.h>
#include <drm/drm_framebuffer.h>
#include <drm/drm_gem.h>
#include <drm/drm_modes.h>
#include <linux/iosys-map.h>

#include <dev/pci/drm/drm_crtc_internal.h>

static struct drm_client_dev client;
static const struct drm_client_funcs functions;
static struct drm_client_buffer *shown;
static struct iosys_map shown_map;
/* What a program has drawn, if that is what is seen instead. */
static struct drm_framebuffer *picture;

/* `amdgpu` would put here the console of OpenBSD. */
void
openbsd_drm_client_setup(struct drm_device *dev, const struct drm_format_info *format)
{
}

int
screen_start(struct drm_device *dev)
{
	return -drm_client_init(dev, &client, "windrost", &functions);
}

static int
is_usable(const struct drm_display_mode *mode)
{
	return !(mode->flags & (DRM_MODE_FLAG_INTERLACE | DRM_MODE_FLAG_DBLSCAN)) &&
	    mode->status == MODE_OK;
}

/* The first screen that is on, or null. With `modeset_mutex`. */
static struct drm_mode_set *
first_screen(void)
{
	struct drm_mode_set *set;

	drm_client_for_each_modeset(set, &client) {
		if (set->mode != NULL && set->num_connectors > 0)
			return set;
	}
	return NULL;
}

/*
 * The sizes that the first screen can have, with the one it prefers before the rest. Gives how many there
 * are, at most `most`.
 */
unsigned int
screen_sizes(unsigned int (*sizes)[2], unsigned int most)
{
	const struct drm_display_mode *mode;
	struct drm_mode_set *set;
	unsigned int i, count = 0;

	if (client.dev == NULL || !port_enter("screen"))
		return 0;
	if (drm_client_modeset_probe(&client, 0, 0) != 0)
		goto out;
	mutex_lock(&client.modeset_mutex);
	set = first_screen();
	if (set != NULL && most > 0) {
		sizes[0][0] = set->mode->hdisplay;
		sizes[0][1] = set->mode->vdisplay;
		count = 1;
		mutex_lock(&client.dev->mode_config.mutex);
		list_for_each_entry(mode, &set->connectors[0]->modes, head) {
			for (i = 0; i < count; i++) {
				if (sizes[i][0] == mode->hdisplay && sizes[i][1] == mode->vdisplay)
					break;
			}
			if (i < count || count == most || !is_usable(mode))
				continue;
			sizes[count][0] = mode->hdisplay;
			sizes[count++][1] = mode->vdisplay;
		}
		mutex_unlock(&client.dev->mode_config.mutex);
	}
	mutex_unlock(&client.modeset_mutex);
out:
	port_leave();
	return count;
}

/* The one that the screen prefers, or the one with more images per second. */
static const struct drm_display_mode *
find_mode(struct drm_connector *connector, unsigned int width, unsigned int height)
{
	const struct drm_display_mode *mode, *best = NULL;

	list_for_each_entry(mode, &connector->modes, head) {
		if (mode->hdisplay != width || mode->vdisplay != height || !is_usable(mode))
			continue;
		if (mode->type & DRM_MODE_TYPE_PREFERRED)
			return mode;
		if (best == NULL || drm_mode_vrefresh(mode) > drm_mode_vrefresh(best))
			best = mode;
	}
	return best;
}

/* Every screen that can have that size takes it, and the others are turned off. */
static int
choose(unsigned int width, unsigned int height, struct drm_framebuffer *fb)
{
	struct drm_device *dev = client.dev;
	struct drm_mode_set *set;
	int i, error = -EINVAL;

	mutex_lock(&client.modeset_mutex);
	drm_client_for_each_modeset(set, &client) {
		const struct drm_display_mode *mode = NULL;

		mutex_lock(&dev->mode_config.mutex);
		if (set->mode != NULL && set->num_connectors > 0)
			mode = find_mode(set->connectors[0], width, height);
		drm_mode_destroy(dev, set->mode);
		set->mode = mode != NULL ? drm_mode_duplicate(dev, mode) : NULL;
		mutex_unlock(&dev->mode_config.mutex);
		set->x = set->y = 0;
		set->fb = NULL;
		if (set->mode != NULL) {
			set->fb = fb;
			error = 0;
			continue;
		}
		for (i = 0; i < set->num_connectors; i++) {
			drm_connector_put(set->connectors[i]);
			set->connectors[i] = NULL;
		}
		set->num_connectors = 0;
	}
	mutex_unlock(&client.modeset_mutex);
	return error;
}

static void
discard(struct drm_client_buffer *buffer)
{
	drm_client_buffer_vunmap(buffer);
	drm_client_buffer_delete(buffer);
}

/* The screens that are on show it from now on. With `port_enter`. */
static int
put(struct drm_framebuffer *fb)
{
	struct drm_mode_set *set;

	mutex_lock(&client.modeset_mutex);
	drm_client_for_each_modeset(set, &client) {
		if (set->mode != NULL)
			set->fb = fb;
	}
	mutex_unlock(&client.modeset_mutex);
	/* It waits for the screens to have changed. */
	return drm_client_modeset_commit_locked(&client);
}

static struct drm_framebuffer *
wrap(struct drm_gem_object *object, unsigned long long from, unsigned int width, unsigned int height,
    unsigned int pitch)
{
	struct drm_mode_fb_cmd2 request = {
		.width = width,
		.height = height,
		.pixel_format = DRM_FORMAT_XRGB8888,
		.pitches = { pitch },
		.offsets = { from },
	};
	struct drm_framebuffer *fb;
	int error;

	/* The DRM of OpenBSD does not look at whether it is all there. */
	if (width == 0 || height == 0 || pitch < width * 4ULL || from > UINT_MAX ||
	    from + (height - 1ULL) * pitch + width * 4ULL > object->size)
		return ERR_PTR(-EINVAL);
	error = drm_gem_handle_create(client.file, object, &request.handles[0]);
	if (error)
		return ERR_PTR(error);
	fb = drm_internal_framebuffer_create(client.dev, &request, client.file);
	drm_gem_handle_delete(client.file, request.handles[0]);
	return fb;
}

int
screen_picture(void *what, unsigned long long from, unsigned int width, unsigned int height,
    unsigned int pitch)
{
	struct drm_framebuffer *fb = NULL, *before = picture;
	int error = 0;

	if (client.dev == NULL || shown == NULL)
		return ENXIO;
	if (!port_enter("picture"))
		return EBUSY;
	if (what != NULL) {
		error = -EINVAL;
		if (shown->fb->width != width || shown->fb->height != height)
			goto out;
		fb = wrap(container_of((struct uvm_object *)what, struct drm_gem_object, uobj), from,
		    width, height, pitch);
		if (IS_ERR(fb)) {
			error = PTR_ERR(fb);
			goto out;
		}
	}
	error = put(fb != NULL ? fb : shown->fb);
	if (error) {
		(void)put(before != NULL ? before : shown->fb);
		before = fb;
	} else
		picture = fb;
	if (before != NULL)
		drm_framebuffer_put(before);
out:
	port_leave();
	return -error;
}

/*
 * Changes the size, and tells where to draw and how many bytes each line has. If it cannot, it stays as it
 * was, with the same memory.
 */
int
screen_set(unsigned int width, unsigned int height, unsigned long long *address, unsigned int *pitch)
{
	struct drm_client_buffer *buffer;
	struct iosys_map map;
	int error;

	if (client.dev == NULL)
		return ENXIO;
	if (!port_enter("screen"))
		return EBUSY;
	if (shown != NULL && shown->fb->width == width && shown->fb->height == height) {
		error = 0;
		goto out;
	}
	buffer = drm_client_framebuffer_create(&client, width, height, DRM_FORMAT_XRGB8888);
	if (IS_ERR(buffer)) {
		error = PTR_ERR(buffer);
		goto out;
	}
	error = drm_client_buffer_vmap(buffer, &map);
	if (error) {
		drm_client_buffer_delete(buffer);
		goto out;
	}
	iosys_map_memset(&map, 0, 0, (size_t)buffer->fb->pitches[0] * height);

	/* No program can take the screen: there is no need to ask whose it is. */
	error = drm_client_modeset_probe(&client, 0, 0);
	if (error == 0)
		error = choose(width, height, buffer->fb);
	if (error == 0)
		error = drm_client_modeset_commit_locked(&client);
	if (error == 0) {
		if (shown != NULL)
			discard(shown);
		shown = buffer;
		shown_map = map;
	} else {
		printf("driver: the screen cannot be %ux%u (%d)\n", width, height, error);
		if (shown != NULL && drm_client_modeset_probe(&client, 0, 0) == 0 &&
		    choose(shown->fb->width, shown->fb->height, shown->fb) == 0)
			(void)drm_client_modeset_commit_locked(&client);
		discard(buffer);
	}
out:
	if (error == 0) {
		*address = (unsigned long long)(shown_map.is_iomem ?
		    (void *)shown_map.vaddr_iomem : shown_map.vaddr);
		*pitch = shown->fb->pitches[0];
	}
	port_leave();
	return -error;
}
