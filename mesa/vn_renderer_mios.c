/*
 * SPDX-License-Identifier: MIT
 *
 * The part of Venus that talks to the kernel of windrost. It takes the place of vn_renderer_virtgpu.c, which
 * is for Linux, and follows the shape of vn_renderer_vtest.c:
 *
 * Copyright 2019 Google LLC
 * based in part on virgl which is:
 * Copyright 2014, 2015 Red Hat.
 *
 * The structures and the functions are those of `comun/src/nt.rs` and `usuario/ntdll/src/syscalls.rs`.
 */

#include "virtio/virtio-gpu/venus_hw.h"

#include <windows.h>

#include "util/os_time.h"
#include "util/sparse_array.h"
#include "util/u_dynarray.h"

#include "vn_renderer_internal.h"

#define MIOS_PCI_VENDOR_ID 0x1af4
#define MIOS_PCI_DEVICE_ID 0x1050

#define MIOS_GPU_VENUS 1
#define MIOS_GPU_RINGS 64
#define MIOS_GPU_MOST_FENCES 4096
#define MIOS_GPU_VISIBLE 0x1
#define MIOS_GPU_SHAREABLE 0x2

#define MIOS_STATUS_SUCCESS 0
#define MIOS_STATUS_TIMEOUT 0x102

struct mios_gpu_information {
   uint32_t kind;
   uint32_t protocol_size;
   uint64_t visible;
};

struct mios_gpu_fence {
   uint32_t ring;
   uint32_t reserved;
   uint64_t value;
};

struct mios_gpu_memory {
   uint64_t id;
   uint64_t size;
   uint32_t flags;
   uint32_t resource;
   uint64_t orders;
   uint32_t orders_size;
   uint32_t reserved;
};

struct mios_functions {
   LONG(NTAPI *open)(HANDLE *gpu,
                     struct mios_gpu_information *information,
                     void *protocol,
                     uint32_t size);
   LONG(NTAPI *submit)(HANDLE gpu,
                       uint32_t ring,
                       const void *orders,
                       uint32_t size,
                       uint64_t *fence);
   LONG(NTAPI *wait)(HANDLE gpu,
                     const struct mios_gpu_fence *fences,
                     uint32_t count,
                     uint8_t any,
                     const int64_t *timeout);
   LONG(NTAPI *create_memory)(HANDLE *memory,
                              HANDLE gpu,
                              struct mios_gpu_memory *request);
   LONG(NTAPI *map_memory)(HANDLE memory, void **address);
   LONG(NTAPI *unmap)(HANDLE process, void *address);
};

struct mios_shmem {
   struct vn_renderer_shmem base;
};

struct mios_bo {
   struct vn_renderer_bo base;
   uint32_t flags;
   HANDLE memory;
};

/* the counter reaches value when the fence is done */
struct mios_point {
   uint64_t value;
   struct mios_gpu_fence fence;
};

struct mios_sync {
   struct vn_renderer_sync base;
   uint64_t value;
   /* struct mios_point, from the first submitted to the last */
   struct util_dynarray points;
};

struct mios {
   struct vn_renderer base;
   struct vn_instance *instance;

   struct mios_functions nt;
   HANDLE gpu;
   struct virgl_renderer_capset_venus capset;

   /* protects all the syncs, and is signaled when any of them changes */
   mtx_t sync_mutex;
   cnd_t sync_changed;

   struct util_sparse_array shmem_array;
   struct util_sparse_array bo_array;
   struct vn_renderer_shmem_cache shmem_cache;
};

static bool
mios_fence_is_done(struct mios *mios, const struct mios_gpu_fence *fence)
{
   const int64_t now = 0;
   return mios->nt.wait(mios->gpu, fence, 1, false, &now) ==
          MIOS_STATUS_SUCCESS;
}

/* Brings the counter up to date. With sync_mutex. */
static void
mios_sync_update(struct mios *mios, struct mios_sync *sync)
{
   struct mios_point *points = util_dynarray_begin(&sync->points);
   const uint32_t count =
      util_dynarray_num_elements(&sync->points, struct mios_point);
   uint32_t kept = 0;
   for (uint32_t i = 0; i < count; i++) {
      if (points[i].value <= sync->value)
         continue;
      if (mios_fence_is_done(mios, &points[i].fence))
         sync->value = points[i].value;
      else
         points[kept++] = points[i];
   }
   sync->points.size = kept * sizeof(struct mios_point);
}

/* The fence that has to be waited for to reach a value, if it has been submitted. With sync_mutex. */
static const struct mios_point *
mios_sync_find(struct mios_sync *sync, uint64_t value)
{
   const struct mios_point *best = NULL;
   util_dynarray_foreach (&sync->points, struct mios_point, point) {
      if (point->value >= value && (!best || point->value < best->value))
         best = point;
   }
   return best;
}

static VkResult
mios_sync_set(struct mios *mios, struct mios_sync *sync, uint64_t val)
{
   mtx_lock(&mios->sync_mutex);
   sync->value = val;
   util_dynarray_clear(&sync->points);
   cnd_broadcast(&mios->sync_changed);
   mtx_unlock(&mios->sync_mutex);
   return VK_SUCCESS;
}

static VkResult
mios_sync_write(struct vn_renderer *renderer,
                struct vn_renderer_sync *_sync,
                uint64_t val)
{
   struct mios *mios = (struct mios *)renderer;
   struct mios_sync *sync = (struct mios_sync *)_sync;

   /* what is submitted for higher values still counts */
   mtx_lock(&mios->sync_mutex);
   sync->value = MAX2(sync->value, val);
   cnd_broadcast(&mios->sync_changed);
   mtx_unlock(&mios->sync_mutex);
   return VK_SUCCESS;
}

static VkResult
mios_sync_read(struct vn_renderer *renderer,
               struct vn_renderer_sync *_sync,
               uint64_t *val)
{
   struct mios *mios = (struct mios *)renderer;
   struct mios_sync *sync = (struct mios_sync *)_sync;

   mtx_lock(&mios->sync_mutex);
   mios_sync_update(mios, sync);
   *val = sync->value;
   mtx_unlock(&mios->sync_mutex);
   return VK_SUCCESS;
}

static VkResult
mios_sync_reset(struct vn_renderer *renderer, struct vn_renderer_sync *sync)
{
   return mios_sync_set((struct mios *)renderer, (struct mios_sync *)sync, 0);
}

static void
mios_sync_destroy(struct vn_renderer *renderer, struct vn_renderer_sync *_sync)
{
   struct mios_sync *sync = (struct mios_sync *)_sync;
   util_dynarray_fini(&sync->points);
   free(sync);
}

static VkResult
mios_sync_create(struct vn_renderer *renderer,
                 uint64_t initial_val,
                 struct vn_renderer_sync **out_sync)
{
   struct mios_sync *sync = calloc(1, sizeof(*sync));
   if (!sync)
      return VK_ERROR_OUT_OF_HOST_MEMORY;

   sync->value = initial_val;
   util_dynarray_init(&sync->points, NULL);
   *out_sync = &sync->base;
   return VK_SUCCESS;
}

static VkResult
mios_submit(struct vn_renderer *renderer,
            const struct vn_renderer_submit_batch *batch)
{
   struct mios *mios = (struct mios *)renderer;
   struct mios_gpu_fence fence = { .ring = batch->ring_idx };

   /* It is held while submitting, so that the points of a sync are in order. */
   mtx_lock(&mios->sync_mutex);
   const LONG status = mios->nt.submit(mios->gpu, batch->ring_idx, batch->cs_data,
                                       batch->cs_size, &fence.value);
   if (status != MIOS_STATUS_SUCCESS) {
      mtx_unlock(&mios->sync_mutex);
      vn_log(mios->instance, "failed to submit: 0x%lx", status);
      return VK_ERROR_DEVICE_LOST;
   }
   for (uint32_t i = 0; i < batch->sync_count; i++) {
      struct mios_sync *sync = (struct mios_sync *)batch->syncs[i];
      const struct mios_point point = {
         .value = batch->sync_values[i],
         .fence = fence,
      };
      util_dynarray_append(&sync->points, point);
   }
   if (batch->sync_count)
      cnd_broadcast(&mios->sync_changed);
   mtx_unlock(&mios->sync_mutex);

   return VK_SUCCESS;
}

/* What is left until a moment, for the kernel: in units of 100 ns, and negative because it starts to count
 * now. */
static int64_t
mios_time_left(int64_t until)
{
   const int64_t left = until - os_time_get_nano();
   return left > 0 ? -DIV_ROUND_UP(left, 100) : 0;
}

static VkResult
mios_wait(struct vn_renderer *renderer, const struct vn_renderer_wait *wait)
{
   /* When some of what is waited for has not been submitted, how often it is looked at again. */
   const int64_t turn_ns = 1000000;

   struct mios *mios = (struct mios *)renderer;
   const int64_t until = os_time_get_absolute_timeout(wait->timeout);
   const bool forever = until == (int64_t)OS_TIMEOUT_INFINITE;

   STACK_ARRAY(struct mios_gpu_fence, fences, wait->sync_count);
   VkResult result = VK_SUCCESS;
   while (true) {
      uint32_t reached = 0, count = 0;
      mtx_lock(&mios->sync_mutex);
      for (uint32_t i = 0; i < wait->sync_count; i++) {
         struct mios_sync *sync = (struct mios_sync *)wait->syncs[i];
         const uint64_t value = wait->sync_values[i];
         if (sync->value < value)
            mios_sync_update(mios, sync);
         if (sync->value >= value) {
            reached++;
            continue;
         }
         const struct mios_point *point = mios_sync_find(sync, value);
         if (point && count < MIOS_GPU_MOST_FENCES)
            fences[count++] = point->fence;
      }
      if (reached == wait->sync_count || (wait->wait_any && reached)) {
         mtx_unlock(&mios->sync_mutex);
         break;
      }
      if (!forever && os_time_get_nano() >= until) {
         mtx_unlock(&mios->sync_mutex);
         result = VK_TIMEOUT;
         break;
      }
      if (!count) {
         /* Nothing has been submitted yet: another thread will do it. */
         struct timespec turn;
         timespec_get(&turn, TIME_UTC);
         turn.tv_nsec += turn_ns;
         if (turn.tv_nsec >= 1000000000) {
            turn.tv_nsec -= 1000000000;
            turn.tv_sec++;
         }
         cnd_timedwait(&mios->sync_changed, &mios->sync_mutex, &turn);
         mtx_unlock(&mios->sync_mutex);
         continue;
      }
      mtx_unlock(&mios->sync_mutex);

      /* With only one it is enough, but one that is not submitted yet may be the first. */
      const bool is_short = wait->wait_any && reached + count < wait->sync_count;
      int64_t timeout = forever ? INT64_MIN : mios_time_left(until);
      if (is_short)
         timeout = MAX2(timeout, -turn_ns / 100);
      const LONG status =
         mios->nt.wait(mios->gpu, fences, count, wait->wait_any,
                       forever && !is_short ? NULL : &timeout);
      if (status != MIOS_STATUS_SUCCESS && status != MIOS_STATUS_TIMEOUT) {
         vn_log(mios->instance, "failed to wait: 0x%lx", status);
         result = VK_ERROR_DEVICE_LOST;
         break;
      }
   }
   STACK_ARRAY_FINISH(fences);

   return result;
}

/* Returns the memory, or NULL. */
static HANDLE
mios_create_memory(struct mios *mios,
                   uint64_t id,
                   uint64_t size,
                   uint32_t flags,
                   const struct vn_renderer_submit_batch *batch,
                   uint32_t *res_id)
{
   struct mios_gpu_memory request = {
      .id = id,
      .size = size,
      .flags = flags,
      .orders = batch ? (uintptr_t)batch->cs_data : 0,
      .orders_size = batch ? batch->cs_size : 0,
   };
   HANDLE memory = NULL;
   const LONG status = mios->nt.create_memory(&memory, mios->gpu, &request);
   if (status != MIOS_STATUS_SUCCESS) {
      vn_log(mios->instance, "failed to create memory of %llu bytes: 0x%lx",
             (unsigned long long)size, status);
      return NULL;
   }
   *res_id = request.resource;
   return memory;
}

static void *
mios_map_memory(struct mios *mios, HANDLE memory)
{
   void *address = NULL;
   const LONG status = mios->nt.map_memory(memory, &address);
   if (status != MIOS_STATUS_SUCCESS) {
      vn_log(mios->instance, "failed to map memory: 0x%lx", status);
      return NULL;
   }
   return address;
}

static void
mios_bo_invalidate(struct vn_renderer *renderer,
                   struct vn_renderer_bo *bo,
                   VkDeviceSize offset,
                   VkDeviceSize size)
{
   /* nop: the kernel maps it as the renderer says */
}

static void
mios_bo_flush(struct vn_renderer *renderer,
              struct vn_renderer_bo *bo,
              VkDeviceSize offset,
              VkDeviceSize size)
{
   /* nop */
}

static void *
mios_bo_map(struct vn_renderer *renderer,
            struct vn_renderer_bo *_bo,
            void *placed_addr)
{
   struct mios *mios = (struct mios *)renderer;
   struct mios_bo *bo = (struct mios_bo *)_bo;

   /* VK_EXT_map_memory_placed is not offered on Windows. */
   if (placed_addr)
      return NULL;
   if (!bo->base.mmap_ptr && (bo->flags & MIOS_GPU_VISIBLE))
      bo->base.mmap_ptr = mios_map_memory(mios, bo->memory);
   return bo->base.mmap_ptr;
}

static int
mios_bo_export_dma_buf(struct vn_renderer *renderer, struct vn_renderer_bo *bo)
{
   return -1;
}

static bool
mios_bo_destroy(struct vn_renderer *renderer, struct vn_renderer_bo *_bo)
{
   struct mios *mios = (struct mios *)renderer;
   struct mios_bo *bo = (struct mios_bo *)_bo;

   /* The number may be used again as soon as the memory is gone. */
   void *address = bo->base.mmap_ptr;
   const HANDLE memory = bo->memory;
   bo->base.mmap_ptr = NULL;
   bo->memory = NULL;
   if (address)
      mios->nt.unmap(GetCurrentProcess(), address);
   CloseHandle(memory);
   return true;
}

static VkResult
mios_bo_create_from_device_memory(
   struct vn_renderer *renderer,
   struct vn_renderer_submit_batch *batch,
   VkDeviceSize size,
   vn_object_id mem_id,
   VkMemoryPropertyFlags flags,
   VkExternalMemoryHandleTypeFlags external_handles,
   struct vn_renderer_bo **out_bo)
{
   struct mios *mios = (struct mios *)renderer;
   uint32_t blob_flags = 0;
   if (flags & VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT)
      blob_flags |= MIOS_GPU_VISIBLE;
   if (external_handles)
      blob_flags |= MIOS_GPU_SHAREABLE;

   uint32_t res_id;
   const HANDLE memory =
      mios_create_memory(mios, mem_id, size, blob_flags, batch, &res_id);
   if (!memory)
      return VK_ERROR_OUT_OF_DEVICE_MEMORY;

   struct mios_bo *bo = util_sparse_array_get(&mios->bo_array, res_id);
   *bo = (struct mios_bo){
      .base = {
         .refcount = VN_REFCOUNT_INIT(1),
         .res_id = res_id,
         .mmap_size = size,
      },
      .flags = blob_flags,
      .memory = memory,
   };
   *out_bo = &bo->base;

   return VK_SUCCESS;
}

static void
mios_shmem_destroy_now(struct vn_renderer *renderer,
                       struct vn_renderer_shmem *shmem)
{
   struct mios *mios = (struct mios *)renderer;
   mios->nt.unmap(GetCurrentProcess(), shmem->mmap_ptr);
}

static void
mios_shmem_destroy(struct vn_renderer *renderer,
                   struct vn_renderer_shmem *shmem)
{
   struct mios *mios = (struct mios *)renderer;
   if (!vn_renderer_shmem_cache_add(&mios->shmem_cache, shmem))
      mios_shmem_destroy_now(renderer, shmem);
}

static struct vn_renderer_shmem *
mios_shmem_create(struct vn_renderer *renderer, size_t size)
{
   struct mios *mios = (struct mios *)renderer;

   struct vn_renderer_shmem *cached =
      vn_renderer_shmem_cache_get(&mios->shmem_cache, size);
   if (cached) {
      cached->refcount = VN_REFCOUNT_INIT(1);
      return cached;
   }

   uint32_t res_id;
   const HANDLE memory =
      mios_create_memory(mios, 0, size, MIOS_GPU_VISIBLE, NULL, &res_id);
   if (!memory)
      return NULL;
   void *address = mios_map_memory(mios, memory);
   /* It lasts as long as it is mapped. */
   CloseHandle(memory);
   if (!address)
      return NULL;

   struct mios_shmem *shmem = util_sparse_array_get(&mios->shmem_array, res_id);
   *shmem = (struct mios_shmem){
      .base = {
         .refcount = VN_REFCOUNT_INIT(1),
         .res_id = res_id,
         .mmap_size = size,
         .mmap_ptr = address,
      },
   };
   return &shmem->base;
}

static void
mios_destroy(struct vn_renderer *renderer, const VkAllocationCallbacks *alloc)
{
   struct mios *mios = (struct mios *)renderer;

   vn_renderer_shmem_cache_fini(&mios->shmem_cache);
   if (mios->gpu)
      CloseHandle(mios->gpu);
   cnd_destroy(&mios->sync_changed);
   mtx_destroy(&mios->sync_mutex);
   util_sparse_array_finish(&mios->shmem_array);
   util_sparse_array_finish(&mios->bo_array);
   vk_free(alloc, mios);
}

static bool
mios_find_functions(struct mios_functions *nt)
{
   const HMODULE ntdll = GetModuleHandleW(L"ntdll.dll");
   if (!ntdll)
      return false;
#define FIND(field, name) nt->field = (void *)GetProcAddress(ntdll, name)
   FIND(open, "NtOpenGpu");
   FIND(submit, "NtSubmitGpu");
   FIND(wait, "NtWaitGpu");
   FIND(create_memory, "NtCreateGpuMemory");
   FIND(map_memory, "NtMapGpuMemory");
   FIND(unmap, "NtUnmapViewOfSection");
#undef FIND
   return nt->open && nt->submit && nt->wait && nt->create_memory &&
          nt->map_memory && nt->unmap;
}

static void
mios_init_info(struct mios *mios)
{
   struct vn_renderer_info *info = &mios->base.info;
   const struct virgl_renderer_capset_venus *capset = &mios->capset;

   info->pci.vendor_id = MIOS_PCI_VENDOR_ID;
   info->pci.device_id = MIOS_PCI_DEVICE_ID;

   info->has_dma_buf_import = false;
   info->has_external_sync = false;
   info->has_timeline_sync = !VN_PERF(NO_TIMELINE_SYNC);
   info->has_implicit_fencing = false;
   info->max_timeline_count = MIOS_GPU_RINGS;

   info->wire_format_version = capset->wire_format_version;
   info->vk_xml_version = capset->vk_xml_version;
   info->vk_ext_command_serialization_spec_version =
      capset->vk_ext_command_serialization_spec_version;
   info->vk_mesa_venus_protocol_spec_version =
      capset->vk_mesa_venus_protocol_spec_version;

   STATIC_ASSERT(sizeof(info->vk_extension_mask) >=
                 sizeof(capset->vk_extension_mask1));
   memcpy(info->vk_extension_mask, capset->vk_extension_mask1,
          sizeof(capset->vk_extension_mask1));
}

static VkResult
mios_init(struct mios *mios)
{
   util_sparse_array_init(&mios->shmem_array, sizeof(struct mios_shmem), 1024);
   util_sparse_array_init(&mios->bo_array, sizeof(struct mios_bo), 1024);
   mtx_init(&mios->sync_mutex, mtx_plain);
   cnd_init(&mios->sync_changed);
   vn_renderer_shmem_cache_init(&mios->shmem_cache, &mios->base,
                                mios_shmem_destroy_now);

   if (!mios_find_functions(&mios->nt))
      return VK_ERROR_INITIALIZATION_FAILED;

   struct mios_gpu_information information;
   const LONG status = mios->nt.open(&mios->gpu, &information, &mios->capset,
                                     sizeof(mios->capset));
   if (status != MIOS_STATUS_SUCCESS) {
      mios->gpu = NULL;
      return VK_ERROR_INITIALIZATION_FAILED;
   }
   const struct virgl_renderer_capset_venus *capset = &mios->capset;
   if (information.kind != MIOS_GPU_VENUS || !capset->wire_format_version ||
       !capset->supports_blob_id_0 || !capset->allow_vk_wait_syncs ||
       !capset->supports_multiple_timelines || capset->use_guest_vram) {
      vn_log(mios->instance, "the renderer lacks something that is needed");
      return VK_ERROR_INITIALIZATION_FAILED;
   }

   mios_init_info(mios);

   mios->base.ops.destroy = mios_destroy;
   mios->base.ops.submit = mios_submit;
   mios->base.ops.wait = mios_wait;

   mios->base.shmem_ops.create = mios_shmem_create;
   mios->base.shmem_ops.destroy = mios_shmem_destroy;

   mios->base.bo_ops.create_from_device_memory =
      mios_bo_create_from_device_memory;
   mios->base.bo_ops.create_from_dma_buf = NULL;
   mios->base.bo_ops.destroy = mios_bo_destroy;
   mios->base.bo_ops.export_dma_buf = mios_bo_export_dma_buf;
   mios->base.bo_ops.export_sync_file =
      vn_renderer_bo_export_sync_file_internal;
   mios->base.bo_ops.map = mios_bo_map;
   mios->base.bo_ops.flush = mios_bo_flush;
   mios->base.bo_ops.invalidate = mios_bo_invalidate;

   mios->base.sync_ops.create = mios_sync_create;
   mios->base.sync_ops.create_from_syncobj = NULL;
   mios->base.sync_ops.destroy = mios_sync_destroy;
   mios->base.sync_ops.export_syncobj = NULL;
   mios->base.sync_ops.reset = mios_sync_reset;
   mios->base.sync_ops.read = mios_sync_read;
   mios->base.sync_ops.write = mios_sync_write;

   return VK_SUCCESS;
}

VkResult
vn_renderer_create_mios(struct vn_instance *instance,
                        const VkAllocationCallbacks *alloc,
                        struct vn_renderer **renderer)
{
   struct mios *mios = vk_zalloc(alloc, sizeof(*mios), VN_DEFAULT_ALIGN,
                                 VK_SYSTEM_ALLOCATION_SCOPE_INSTANCE);
   if (!mios)
      return VK_ERROR_OUT_OF_HOST_MEMORY;

   mios->instance = instance;
   const VkResult result = mios_init(mios);
   if (result != VK_SUCCESS) {
      mios_destroy(&mios->base, alloc);
      return result;
   }
   *renderer = &mios->base;

   if (VN_DEBUG(INIT))
      vn_log(mios->instance, "windrost backend initialized");

   return VK_SUCCESS;
}
