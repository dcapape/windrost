/*
 * A card made only of memory: what a program sees of DRM can be checked with it where there is no
 * Radeon. It does what `amdgpu` does with the memory it shows: it gives it when it is touched, and it
 * takes it away to move it.
 */
#include "program.h"

#include <sys/systm.h>
#include <sys/device.h>
#include <sys/malloc.h>
#include <machine/bus.h>
#include <uvm/uvm_fault.h>

#include <drm/drm_device.h>
#include <drm/drm_drv.h>
#include <drm/drm_file.h>
#include <drm/drm_gem.h>
#include <drm/drm_ioctl.h>
#include <drm/drm_vma_manager.h>
#include <linux/highmem.h>
#include <linux/slab.h>

#include "host.h"

#define MOST_PAGES 1024

struct pretend_object {
	struct drm_gem_object base;
	struct rwlock lock;
	struct vm_page *pages[MOST_PAGES];
};

/* Of the check in ejemplos/src/bin/radeon.rs. */
struct pretend_create { u64 size, offset; u32 handle, reserved; };
struct pretend_move { u32 handle, moved; };
struct pretend_look { u64 offset; u32 handle, value; };

static struct pretend_object *
to_pretend(struct drm_gem_object *base)
{
	return container_of(base, struct pretend_object, base);
}

static void
pretend_free(struct drm_gem_object *base)
{
	struct pretend_object *object = to_pretend(base);
	int i;

	for (i = 0; i < nitems(object->pages); i++) {
		if (object->pages[i] != NULL)
			__free_page(object->pages[i]);
	}
	drm_gem_object_release(base);
	kfree(object);
}

static int
pretend_fault(struct uvm_faultinfo *info, vaddr_t address, vm_page_t *pages, int count, int center,
    vm_fault_t type, vm_prot_t access, int flags)
{
	struct uvm_object *base = info->entry->object.uvm_obj;
	struct pretend_object *object = to_pretend(container_of(base, struct drm_gem_object, uobj));
	u_long index = atop(address - info->entry->start);
	int error;

	if (index >= atop(object->base.size))
		return EACCES;
	rw_enter_write(&object->lock);
	error = pmap_enter(info->orig_map->pmap, address,
	    VM_PAGE_TO_PHYS(object->pages[index]) | PMAP_WC, info->entry->protection, PMAP_CANFAIL);
	rw_exit_write(&object->lock);
	return error;
}

static void
pretend_reference(struct uvm_object *object)
{
	drm_gem_object_get(container_of(object, struct drm_gem_object, uobj));
}

static void
pretend_detach(struct uvm_object *object)
{
	drm_gem_object_put(container_of(object, struct drm_gem_object, uobj));
}

static const struct uvm_pagerops pretend_pager = {
	.pgo_fault = pretend_fault,
	.pgo_reference = pretend_reference,
	.pgo_detach = pretend_detach,
};

static int
pretend_mmap(struct drm_gem_object *base, vm_prot_t protection, voff_t offset, vsize_t size)
{
	return 0;
}

static const struct drm_gem_object_funcs pretend_functions = {
	.free = pretend_free,
	.mmap = pretend_mmap,
	.vm_ops = &pretend_pager,
};

static int
pretend_create(struct drm_device *dev, void *data, struct drm_file *file)
{
	struct pretend_create *request = data;
	struct pretend_object *object;
	int i, error;

	if (request->size == 0 || request->size > ptoa(MOST_PAGES))
		return -EINVAL;
	object = kzalloc(sizeof(*object), GFP_KERNEL);
	if (object == NULL)
		return -ENOMEM;
	rw_init(&object->lock, "pretend");
	object->base.funcs = &pretend_functions;
	drm_gem_private_object_init(dev, &object->base, round_page(request->size));
	for (i = 0; i < atop(object->base.size); i++) {
		object->pages[i] = alloc_page(GFP_KERNEL | __GFP_ZERO);
		if (object->pages[i] == NULL) {
			error = -ENOMEM;
			goto out;
		}
	}
	error = drm_gem_create_mmap_offset(&object->base);
	if (error == 0)
		error = drm_gem_handle_create(file, &object->base, &request->handle);
	request->offset = drm_vma_node_offset_addr(&object->base.vma_node);
out:
	drm_gem_object_put(&object->base);
	return error;
}

/* All its pages change place, as when the driver needs the room. */
static int
pretend_move(struct drm_device *dev, void *data, struct drm_file *file)
{
	struct pretend_move *request = data;
	struct drm_gem_object *base = drm_gem_object_lookup(file, request->handle);
	struct pretend_object *object;
	int i;

	if (base == NULL)
		return -ENOENT;
	object = to_pretend(base);
	rw_enter_write(&object->lock);
	for (i = 0; i < atop(base->size); i++) {
		struct vm_page *old = object->pages[i], *page = alloc_page(GFP_KERNEL);

		if (page == NULL)
			break;
		pmap_page_protect(old, PROT_NONE);
		uvm_pagecopy(old, page);
		object->pages[i] = page;
		__free_page(old);
	}
	request->moved = i;
	rw_exit_write(&object->lock);
	drm_gem_object_put(base);
	return 0;
}

/* What the card would see there. */
static int
pretend_look(struct drm_device *dev, void *data, struct drm_file *file)
{
	struct pretend_look *request = data;
	struct drm_gem_object *base = drm_gem_object_lookup(file, request->handle);
	struct pretend_object *object;
	int error = -EINVAL;

	if (base == NULL)
		return -ENOENT;
	object = to_pretend(base);
	if (request->offset < base->size && request->offset % 4 == 0) {
		char *page;

		rw_enter_write(&object->lock);
		page = (char *)pmap_map_direct(object->pages[atop(request->offset)]);
		request->value = *(volatile u32 *)(page + (request->offset & PAGE_MASK));
		rw_exit_write(&object->lock);
		error = 0;
	}
	drm_gem_object_put(base);
	return error;
}

static const struct drm_ioctl_desc pretend_calls[] = {
	[0] = {
		.cmd = DRM_IOWR(DRM_COMMAND_BASE, struct pretend_create),
		.flags = DRM_RENDER_ALLOW, .func = pretend_create, .name = "create",
	},
	[1] = {
		.cmd = DRM_IOWR(DRM_COMMAND_BASE + 1, struct pretend_move),
		.flags = DRM_RENDER_ALLOW, .func = pretend_move, .name = "move",
	},
	[2] = {
		.cmd = DRM_IOWR(DRM_COMMAND_BASE + 2, struct pretend_look),
		.flags = DRM_RENDER_ALLOW, .func = pretend_look, .name = "look",
	},
};

static const struct drm_driver pretend_driver = {
	.driver_features = DRIVER_GEM | DRIVER_RENDER | DRIVER_SYNCOBJ | DRIVER_SYNCOBJ_TIMELINE,
	.mmap = drm_gem_mmap,
	.ioctls = pretend_calls,
	.num_ioctls = nitems(pretend_calls),
	.name = "pretend",
	.desc = "Only memory",
	.major = 1,
};

extern struct cfdriver drm_cd;

int
pretend_card(void)
{
	static struct device parent = { .dv_xname = "pretend0" };
	struct drm_device *dev;
	int error = 0;

	if (!port_enter("pretend"))
		return EBUSY;
	drm_attach_platform((struct drm_driver *)&pretend_driver, X86_BUS_SPACE_MEM,
	    &pci_bus_dma_tag, &parent, NULL);
	dev = ((struct drm_softc *)drm_cd.cd_devs[0])->sc_drm;
	/* It has no screens: it is only registered so that it can be opened. */
	if (dev->dev_private == NULL)
		error = ENXIO;
	else
		error = -drm_dev_register(dev, 0);
	port_leave();
	return error;
}
