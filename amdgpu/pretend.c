/*
 * A card made only of memory: what a program sees of DRM can be checked with it where there is no
 * Radeon. It does what `amdgpu` does with the memory it shows: it gives it when it is touched, and it
 * takes it away to move it.
 *
 * It also answers the calls of `amdgpu` as the Radeon of a Ryzen 6000 would, so that RADV starts with
 * it. What it is told to draw ends at once, without drawing anything.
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
#include <drm/drm_syncobj.h>
#include <drm/drm_vma_manager.h>
#include <uapi/drm/amdgpu_drm.h>
#include <linux/dma-fence.h>
#include <linux/dma-fence-chain.h>
#include <linux/highmem.h>
#include <linux/iosys-map.h>
#include <linux/slab.h>
#include <linux/uaccess.h>

#include "host.h"
#include "rembrandt.h"

/* 256 MiB: the pieces that programs ask for are not larger. */
#define MOST_PAGES 65536
/* The calls of the check: `amdgpu` does not have these. */
#define FIRST 0x50

struct pretend_object {
	struct drm_gem_object base;
	struct rwlock lock;
	struct vm_page **pages;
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

	for (i = 0; object->pages != NULL && i < atop(base->size); i++) {
		if (object->pages[i] != NULL)
			__free_page(object->pages[i]);
	}
	kvfree(object->pages);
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

static int
pretend_vmap(struct drm_gem_object *base, struct iosys_map *map)
{
	struct pretend_object *object = to_pretend(base);
	void *address = vmap(object->pages, atop(base->size), 0, PAGE_KERNEL);

	if (address == NULL)
		return -ENOMEM;
	iosys_map_set_vaddr(map, address);
	return 0;
}

static void
pretend_vunmap(struct drm_gem_object *base, struct iosys_map *map)
{
	vunmap(map->vaddr, base->size);
}

static const struct drm_gem_object_funcs pretend_functions = {
	.free = pretend_free,
	.vmap = pretend_vmap,
	.vunmap = pretend_vunmap,
	.mmap = pretend_mmap,
	.vm_ops = &pretend_pager,
};

static int
create(struct drm_device *dev, struct drm_file *file, u64 size, u32 *handle)
{
	struct pretend_object *object;
	int i, error = -ENOMEM;

	if (size == 0 || size > ptoa(MOST_PAGES))
		return size == 0 ? -EINVAL : -ENOMEM;
	object = kzalloc(sizeof(*object), GFP_KERNEL);
	if (object == NULL)
		return -ENOMEM;
	rw_init(&object->lock, "pretend");
	object->base.funcs = &pretend_functions;
	drm_gem_private_object_init(dev, &object->base, round_page(size));
	object->pages = kvcalloc(atop(object->base.size), sizeof(*object->pages), GFP_KERNEL);
	if (object->pages == NULL)
		goto out;
	for (i = 0; i < atop(object->base.size); i++) {
		object->pages[i] = alloc_page(GFP_KERNEL | __GFP_ZERO);
		if (object->pages[i] == NULL)
			goto out;
	}
	error = drm_gem_create_mmap_offset(&object->base);
	if (error == 0)
		error = drm_gem_handle_create(file, &object->base, handle);
out:
	drm_gem_object_put(&object->base);
	return error;
}

/* What the kernel asks for to draw on the screen. */
static int
create_dumb(struct drm_file *file, struct drm_device *dev, struct drm_mode_create_dumb *request)
{
	/* Lines longer than what is seen, as those of the real one are. */
	request->pitch = roundup(request->width * request->bpp / 8, 256) + 256;
	request->size = round_page((u64)request->pitch * request->height);
	return create(dev, file, request->size, &request->handle);
}

/* Where its memory is mapped from. */
static int
find_offset(struct drm_file *file, u32 handle, u64 *offset)
{
	struct drm_gem_object *base = drm_gem_object_lookup(file, handle);

	if (base == NULL)
		return -ENOENT;
	*offset = drm_vma_node_offset_addr(&base->vma_node);
	drm_gem_object_put(base);
	return 0;
}

static int
pretend_create(struct drm_device *dev, void *data, struct drm_file *file)
{
	struct pretend_create *request = data;
	int error = create(dev, file, request->size, &request->handle);

	return error ? error : find_offset(file, request->handle, &request->offset);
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

/* ---- The calls of amdgpu ---- */

/* The part that only copies, which is not in the list of Mesa. */
static const struct drm_amdgpu_info_hw_ip copies = {
	.hw_ip_version_major = 5,
	.hw_ip_version_minor = 2,
	.ib_start_alignment = 256,
	.ib_size_alignment = 4,
	.available_rings = 1,
	.ip_discovery_version = 0x50205,
};

static int
gem_create(struct drm_device *dev, void *data, struct drm_file *file)
{
	union drm_amdgpu_gem_create *request = data;
	u32 handle;
	int error = create(dev, file, request->in.bo_size, &handle);

	if (error)
		return error;
	memset(request, 0, sizeof(*request));
	request->out.handle = handle;
	return 0;
}

static int
gem_mmap(struct drm_device *dev, void *data, struct drm_file *file)
{
	union drm_amdgpu_gem_mmap *request = data;

	return find_offset(file, request->in.handle, &request->out.addr_ptr);
}

static int
context(struct drm_device *dev, void *data, struct drm_file *file)
{
	union drm_amdgpu_ctx *request = data;
	static atomic_t last;
	bool is_new = request->in.op == AMDGPU_CTX_OP_ALLOC_CTX;

	/* The state is also this: nothing has gone wrong. */
	memset(request, 0, sizeof(*request));
	if (is_new)
		request->out.alloc.ctx_id = atomic_inc_return(&last);
	return 0;
}

/* The signal is given: what it waited for has ended. */
static int
signal(struct drm_file *file, u32 handle, u64 point)
{
	struct drm_syncobj *syncobj = drm_syncobj_find(file, handle);
	struct dma_fence *fence;
	struct dma_fence_chain *chain = NULL;

	if (syncobj == NULL)
		return -ENOENT;
	if (point != 0) {
		chain = dma_fence_chain_alloc();
		if (chain == NULL) {
			drm_syncobj_put(syncobj);
			return -ENOMEM;
		}
	}
	fence = dma_fence_get_stub();
	if (chain != NULL)
		drm_syncobj_add_point(syncobj, chain, fence, point);
	else
		drm_syncobj_replace_fence(syncobj, fence);
	dma_fence_put(fence);
	drm_syncobj_put(syncobj);
	return 0;
}

static int
submit(struct drm_device *dev, void *data, struct drm_file *file)
{
	union drm_amdgpu_cs *request = data;
	static atomic64_t last;
	u32 i, j, pieces = 0;

	for (i = 0; i < request->in.num_chunks; i++) {
		struct drm_amdgpu_cs_chunk chunk;
		u64 place;
		u32 size;

		if (copy_from_user(&place, (u64 *)request->in.chunks + i, sizeof(place)) ||
		    copy_from_user(&chunk, (void *)place, sizeof(chunk)))
			return -EFAULT;
		pieces += chunk.chunk_id == AMDGPU_CHUNK_ID_IB;
		if (chunk.chunk_id == AMDGPU_CHUNK_ID_SYNCOBJ_OUT)
			size = sizeof(struct drm_amdgpu_cs_chunk_sem);
		else if (chunk.chunk_id == AMDGPU_CHUNK_ID_SYNCOBJ_TIMELINE_SIGNAL)
			size = sizeof(struct drm_amdgpu_cs_chunk_syncobj);
		else
			continue;
		for (j = 0; j < chunk.length_dw * 4 / size; j++) {
			/* The first one has only the handle, which is also the first thing of the other. */
			struct drm_amdgpu_cs_chunk_syncobj one = { 0 };
			int error;

			if (copy_from_user(&one, (char *)chunk.chunk_data + j * size, size))
				return -EFAULT;
			error = signal(file, one.handle, one.point);
			if (error)
				return error;
		}
	}
	if (pieces == 0)
		return -EINVAL;
	request->out.handle = atomic64_inc_return(&last);
	return 0;
}

static int
tell(struct drm_device *dev, void *data, struct drm_file *file)
{
	struct drm_amdgpu_info *request = data;
	union {
		u32 number;
		u32 registers[16];
		struct drm_amdgpu_info_hw_ip part;
		struct drm_amdgpu_info_firmware firmware;
		struct drm_amdgpu_info_device device;
		struct drm_amdgpu_memory_info memory;
	} answer;
	size_t size;
	u32 i;

	memset(&answer, 0, sizeof(answer));
	switch (request->query) {
	case AMDGPU_INFO_ACCEL_WORKING:
		answer.number = 1;
		size = sizeof(answer.number);
		break;
	case AMDGPU_INFO_HW_IP_COUNT:
		answer.number = request->query_hw_ip.type <= AMDGPU_HW_IP_DMA;
		size = sizeof(answer.number);
		break;
	case AMDGPU_INFO_HW_IP_INFO:
		if (request->query_hw_ip.type == AMDGPU_HW_IP_GFX)
			answer.part = rembrandt.hw_ip_gfx;
		else if (request->query_hw_ip.type == AMDGPU_HW_IP_COMPUTE)
			answer.part = rembrandt.hw_ip_compute;
		else if (request->query_hw_ip.type == AMDGPU_HW_IP_DMA)
			answer.part = copies;
		size = sizeof(answer.part);
		break;
	case AMDGPU_INFO_FW_VERSION:
		if (request->query_fw.fw_type == AMDGPU_INFO_FW_GFX_ME)
			answer.firmware = rembrandt.fw_gfx_me;
		else if (request->query_fw.fw_type == AMDGPU_INFO_FW_GFX_PFP)
			answer.firmware = rembrandt.fw_gfx_pfp;
		else if (request->query_fw.fw_type == AMDGPU_INFO_FW_GFX_MEC)
			answer.firmware = rembrandt.fw_gfx_mec;
		size = sizeof(answer.firmware);
		break;
	case AMDGPU_INFO_READ_MMR_REG:
		if (request->read_mmr_reg.count > nitems(answer.registers))
			return -EINVAL;
		size = request->read_mmr_reg.count * 4;
		for (i = 0; i < request->read_mmr_reg.count; i++) {
			if (request->read_mmr_reg.dword_offset + i == rembrandt.mmr_regs[0])
				answer.registers[i] = rembrandt.mmr_regs[2];
		}
		break;
	case AMDGPU_INFO_DEV_INFO:
		answer.device = rembrandt.dev;
		size = sizeof(answer.device);
		break;
	case AMDGPU_INFO_MEMORY:
		answer.memory = rembrandt.mem;
		size = sizeof(answer.memory);
		break;
	case AMDGPU_INFO_TIMESTAMP:
	case AMDGPU_INFO_VRAM_USAGE:
	case AMDGPU_INFO_VIS_VRAM_USAGE:
	case AMDGPU_INFO_GTT_USAGE:
		size = sizeof(u64);
		break;
	default:
		return -EINVAL;
	}
	return copy_to_user((void *)request->return_pointer, &answer,
	    min_t(size_t, request->return_size, size)) ? -EFAULT : 0;
}

/* The place it has for the card, which nobody looks at, is ready at once. */
static int
place(struct drm_device *dev, void *data, struct drm_file *file)
{
	struct drm_amdgpu_gem_va *request = data;

	if (request->vm_timeline_syncobj_out == 0)
		return 0;
	return signal(file, request->vm_timeline_syncobj_out, request->vm_timeline_point);
}

static int
wait_fences(struct drm_device *dev, void *data, struct drm_file *file)
{
	union drm_amdgpu_wait_fences *request = data;

	memset(request, 0, sizeof(*request));
	request->out.status = 1;
	return 0;
}

/* It leaves zeros, which here is that all went well and has ended. */
static int
nothing(struct drm_device *dev, void *data, struct drm_file *file)
{
	memset(data, 0, 8);
	return 0;
}

static int
refuse(struct drm_device *dev, void *data, struct drm_file *file)
{
	return -EINVAL;
}

#define CALL(number, kind, function) \
	[number] = { \
		.cmd = DRM_IOWR(DRM_COMMAND_BASE + (number), kind), \
		.flags = DRM_RENDER_ALLOW, .func = function, .name = #function, \
	}

static const struct drm_ioctl_desc pretend_calls[] = {
	CALL(DRM_AMDGPU_GEM_CREATE, union drm_amdgpu_gem_create, gem_create),
	CALL(DRM_AMDGPU_GEM_MMAP, union drm_amdgpu_gem_mmap, gem_mmap),
	CALL(DRM_AMDGPU_CTX, union drm_amdgpu_ctx, context),
	CALL(DRM_AMDGPU_BO_LIST, union drm_amdgpu_bo_list, nothing),
	CALL(DRM_AMDGPU_CS, union drm_amdgpu_cs, submit),
	CALL(DRM_AMDGPU_INFO, struct drm_amdgpu_info, tell),
	CALL(DRM_AMDGPU_GEM_METADATA, struct drm_amdgpu_gem_metadata, nothing),
	CALL(DRM_AMDGPU_GEM_WAIT_IDLE, union drm_amdgpu_gem_wait_idle, nothing),
	CALL(DRM_AMDGPU_GEM_VA, struct drm_amdgpu_gem_va, place),
	CALL(DRM_AMDGPU_WAIT_CS, union drm_amdgpu_wait_cs, nothing),
	CALL(DRM_AMDGPU_GEM_OP, struct drm_amdgpu_gem_op, nothing),
	CALL(DRM_AMDGPU_GEM_USERPTR, struct drm_amdgpu_gem_userptr, refuse),
	CALL(DRM_AMDGPU_WAIT_FENCES, union drm_amdgpu_wait_fences, wait_fences),
	CALL(DRM_AMDGPU_VM, union drm_amdgpu_vm, nothing),
	CALL(DRM_AMDGPU_FENCE_TO_HANDLE, union drm_amdgpu_fence_to_handle, refuse),
	CALL(DRM_AMDGPU_SCHED, union drm_amdgpu_sched, nothing),
	CALL(FIRST, struct pretend_create, pretend_create),
	CALL(FIRST + 1, struct pretend_move, pretend_move),
	CALL(FIRST + 2, struct pretend_look, pretend_look),
};

static struct drm_driver pretend_driver = {
	.driver_features = DRIVER_GEM | DRIVER_RENDER | DRIVER_SYNCOBJ | DRIVER_SYNCOBJ_TIMELINE,
	.mmap = drm_gem_mmap,
	.dumb_create = create_dumb,
	.ioctls = pretend_calls,
	.num_ioctls = nitems(pretend_calls),
	/* RADV only starts with this name and these numbers. */
	.name = "amdgpu",
	.desc = "Only memory",
	.major = 3,
	.minor = 64,
};

extern struct cfdriver drm_cd;

int
pretend_card(int with_screen)
{
	static struct device parent = { .dv_xname = "pretend0" };
	struct drm_device *dev;
	int error = 0;

	if (!port_enter("pretend"))
		return EBUSY;
	if (with_screen)
		pretend_driver.driver_features |= DRIVER_MODESET | DRIVER_ATOMIC;
	drm_attach_platform(&pretend_driver, X86_BUS_SPACE_MEM,
	    &pci_bus_dma_tag, &parent, NULL);
	dev = ((struct drm_softc *)drm_cd.cd_devs[0])->sc_drm;
	if (dev->dev_private == NULL)
		error = ENXIO;
	if (error == 0 && with_screen)
		error = -pretend_screen(dev);
	/* So that it can be opened. */
	if (error == 0)
		error = -drm_dev_register(dev, 0);
	if (error == 0 && with_screen)
		error = screen_start(dev);
	port_leave();
	return error;
}
