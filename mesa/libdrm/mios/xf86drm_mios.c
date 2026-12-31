/*
 * The part of libdrm that talks to the system, for windrost: the driver of the card is that of Linux, and
 * its calls go through NtControlDrm.
 */
#include "mios_unix.h"
#include "libsync.h"
#include "sys/ioctl.h"
#include "sys/mman.h"
#undef open
#undef close
#undef fcntl

#include <pthread.h>
#include <stdarg.h>
#include <stdlib.h>
#include <string.h>
#include <windows.h>

#include <xf86drm.h>
#include <amdgpu_drm.h>

/* Looked for when they are needed: in a real Windows they are not there. */
static uint32_t (*nt_open)(void **drm);
static uint32_t (*nt_control)(void *drm, uint32_t number, void *data, uint32_t size, uint32_t *error);
static uint32_t (*nt_map)(void *drm, uint64_t offset, uint64_t size, void **address);
static uint32_t (*nt_unmap)(void *process, void *address);

static int
find_functions(void)
{
   HMODULE ntdll = GetModuleHandleW(L"ntdll.dll");

   if (ntdll == NULL)
      return 0;
   nt_open = (void *)GetProcAddress(ntdll, "NtOpenDrm");
   nt_control = (void *)GetProcAddress(ntdll, "NtControlDrm");
   nt_map = (void *)GetProcAddress(ntdll, "NtMapDrm");
   nt_unmap = (void *)GetProcAddress(ntdll, "NtUnmapViewOfSection");
   return nt_open && nt_control && nt_map && nt_unmap;
}

/* Those of windrost that are not of DRM. */
#define CLOSE_FILE 0x100
#define MERGE_FILES 0x101

#define MOST_CARDS 1024
static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static void *card;
static int cards;
static char used[MOST_CARDS];

static int
fail(int error)
{
   errno = error;
   return -1;
}

static int
is_card(int fd)
{
   return fd >= MIOS_CARDS && fd < MIOS_CARDS + MOST_CARDS;
}

int
mios_open(const char *path)
{
   int result = -1;

   (void)path;
   pthread_mutex_lock(&lock);
   if (cards > 0 || (find_functions() && nt_open(&card) == 0)) {
      for (int i = 0; i < MOST_CARDS; i++) {
         if (!used[i]) {
            used[i] = 1;
            cards++;
            result = MIOS_CARDS + i;
            break;
         }
      }
   }
   pthread_mutex_unlock(&lock);
   return result >= 0 ? result : fail(ENODEV);
}

int
mios_open_any(const char *path, int flags, ...)
{
   va_list rest;
   int mode;

   if (strncmp(path, "renderD", 7) == 0)
      return mios_open(path);
   va_start(rest, flags);
   mode = va_arg(rest, int);
   va_end(rest);
   return _open(path, flags, mode);
}

/* The errors of the driver have the numbers of OpenBSD. */
static int
to_errno(uint32_t error)
{
   switch (error) {
   case 11: return EDEADLK;
   case 35: return EAGAIN;
   case 36: return EINPROGRESS;
   case 37: return EALREADY;
   case 45: return EOPNOTSUPP;
   case 60: return ETIME;
   case 78: return ENOSYS;
   case 87: return EOVERFLOW;
   case 88: return ECANCELED;
   case 91: return ENOTSUP;
   }
   return error < 35 ? (int)error : EIO;
}

static int
control(uint32_t number, void *data, uint32_t size)
{
   uint32_t error = 0;

   if (nt_control(card, number, data, size, &error) != 0)
      return fail(EFAULT);
   return error == 0 ? 0 : fail(to_errno(error));
}

int
mios_merge(int one, int other)
{
   int files[3] = {one - MIOS_FILES, other - MIOS_FILES, 0};

   return control(MERGE_FILES, files, sizeof(files)) == 0 ? files[2] + MIOS_FILES : -1;
}

int
mios_dup(int fd)
{
   /* Joined with itself: another file with the same signal. */
   return is_card(fd) ? mios_open(NULL) : fd >= MIOS_FILES ? mios_merge(fd, fd) : fail(EBADF);
}

int
mios_close(int fd)
{
   if (is_card(fd)) {
      int error = EBADF;

      pthread_mutex_lock(&lock);
      if (used[fd - MIOS_CARDS]) {
         used[fd - MIOS_CARDS] = 0;
         error = 0;
         if (--cards == 0)
            CloseHandle(card);
      }
      pthread_mutex_unlock(&lock);
      return error ? fail(error) : 0;
   }
   if (fd >= MIOS_FILES) {
      fd -= MIOS_FILES;
      return control(CLOSE_FILE, &fd, sizeof(fd));
   }
   return fd < 0 ? fail(EBADF) : _close(fd);
}

int
mios_ioctl(int fd, unsigned long request, void *data)
{
   uint32_t number = request & 0xff;
   struct drm_syncobj_handle *signal = data;
   int result;

   if (!is_card(fd))
      return fail(EBADF);
   if (number == (DRM_IOCTL_SYNCOBJ_FD_TO_HANDLE & 0xff))
      signal->fd -= MIOS_FILES;
   result = control(number, data, request >> 16 & 0x1fff);
   if (number == (DRM_IOCTL_SYNCOBJ_FD_TO_HANDLE & 0xff) ||
       (number == (DRM_IOCTL_SYNCOBJ_HANDLE_TO_FD & 0xff) && result == 0))
      signal->fd += MIOS_FILES;
   return result;
}

void *
mios_mmap(void *address, size_t size, int protection, int flags, int fd, int64_t offset)
{
   void *result = NULL;

   (void)address;
   (void)protection;
   if (!is_card(fd) || flags & MAP_FIXED) {
      errno = EINVAL;
      return MAP_FAILED;
   }
   if (nt_map(card, offset, size, &result) != 0) {
      errno = ENOMEM;
      return MAP_FAILED;
   }
   return result;
}

int
mios_munmap(void *address, size_t size)
{
   (void)size;
   return nt_unmap((void *)-1, address) == 0 ? 0 : fail(EINVAL);
}

/* The time from which the signals are counted, in nanoseconds: that of the driver. */
static int64_t
now(void)
{
   LARGE_INTEGER count, second;

   QueryPerformanceCounter(&count);
   QueryPerformanceFrequency(&second);
   return count.QuadPart / second.QuadPart * 1000000000LL +
          count.QuadPart % second.QuadPart * 1000000000LL / second.QuadPart;
}

int
mios_wait(int fd, int timeout)
{
   int drm = mios_open(NULL), result = -1, error;
   int64_t until = timeout < 0 ? INT64_MAX : now() + timeout * 1000000LL;
   uint32_t signal;

   if (drm < 0)
      return -1;
   if (drmSyncobjCreate(drm, 0, &signal) == 0) {
      result = drmSyncobjImportSyncFile(drm, signal, fd);
      if (result == 0)
         result = drmSyncobjWait(drm, &signal, 1, until, 0, NULL) == 0 ? 0 : -1;
      error = errno;
      drmSyncobjDestroy(drm, signal);
      errno = error;
   }
   error = errno;
   mios_close(drm);
   errno = error;
   return result;
}

/* ---- libdrm ---- */

int
drmIoctl(int fd, unsigned long request, void *data)
{
   int result;

   do {
      result = mios_ioctl(fd, request, data);
   } while (result == -1 && (errno == EINTR || errno == EAGAIN));
   return result;
}

static int
command(int fd, unsigned long direction, unsigned long number, void *data, unsigned long size)
{
   unsigned long request = DRM_IOC(direction, DRM_IOCTL_BASE, DRM_COMMAND_BASE + number, size);

   return drmIoctl(fd, request, data) ? -errno : 0;
}

int
drmCommandWrite(int fd, unsigned long number, void *data, unsigned long size)
{
   return command(fd, DRM_IOC_WRITE, number, data, size);
}

int
drmCommandWriteRead(int fd, unsigned long number, void *data, unsigned long size)
{
   return command(fd, DRM_IOC_READWRITE, number, data, size);
}

/* The names for each model are in a file that is not here: RADV has its own. */
struct amdgpu_device;
void amdgpu_parse_asic_ids(struct amdgpu_device *device) { (void)device; }

void *drmMalloc(int size) { return calloc(1, size); }
void drmFree(void *piece) { free(piece); }
void drmMsg(const char *format, ...) { (void)format; }

void
drmFreeVersion(drmVersionPtr version)
{
   if (version == NULL)
      return;
   free(version->name);
   free(version->date);
   free(version->desc);
   free(version);
}

drmVersionPtr
drmGetVersion(int fd)
{
   struct drm_version about = {0};
   drmVersionPtr version = calloc(1, sizeof(*version));

   if (version == NULL)
      return NULL;
   if (drmIoctl(fd, DRM_IOCTL_VERSION, &about) == 0) {
      /* One more, for the end. */
      version->name = about.name = calloc(1, about.name_len + 1);
      version->date = about.date = calloc(1, about.date_len + 1);
      version->desc = about.desc = calloc(1, about.desc_len + 1);
      if (about.name && about.date && about.desc && drmIoctl(fd, DRM_IOCTL_VERSION, &about) == 0) {
         version->version_major = about.version_major;
         version->version_minor = about.version_minor;
         version->version_patchlevel = about.version_patchlevel;
         version->name_len = about.name_len;
         version->date_len = about.date_len;
         version->desc_len = about.desc_len;
         return version;
      }
   }
   drmFreeVersion(version);
   return NULL;
}

int
drmGetCap(int fd, uint64_t capability, uint64_t *value)
{
   struct drm_get_cap request = {.capability = capability};
   int result = drmIoctl(fd, DRM_IOCTL_GET_CAP, &request);

   if (result == 0)
      *value = request.value;
   return result;
}

int drmGetNodeTypeFromFd(int fd) { return is_card(fd) ? DRM_NODE_RENDER : -1; }
char *drmGetPrimaryDeviceNameFromFd(int fd) { return is_card(fd) ? strdup("card0") : NULL; }
char *drmGetFormatModifierName(uint64_t modifier) { (void)modifier; return NULL; }

int
drmCloseBufferHandle(int fd, uint32_t handle)
{
   struct drm_gem_close request = {.handle = handle};

   return drmIoctl(fd, DRM_IOCTL_GEM_CLOSE, &request);
}

/* The driver refuses these: there is no memory shared through files. */
int drmPrimeHandleToFD(int fd, uint32_t handle, uint32_t flags, int *file) { return fail(ENOSYS); }
int drmPrimeFDToHandle(int fd, int file, uint32_t *handle) { return fail(ENOSYS); }

/* The only card there is, all in one piece of memory. */
struct only_device {
   drmDevice device;
   char *nodes[DRM_NODE_MAX];
   char node[16];
   drmPciBusInfo bus;
   drmPciDeviceInfo info;
};

static int
get_device(drmDevicePtr *result)
{
   struct drm_amdgpu_info_device about = {0};
   struct drm_amdgpu_info request = {
      .return_pointer = (uintptr_t)&about,
      .return_size = sizeof(about),
      .query = AMDGPU_INFO_DEV_INFO,
   };
   struct only_device *only;
   drmVersionPtr version;
   int fd = mios_open(NULL), error = -ENODEV;

   if (fd < 0)
      return -errno;
   version = drmGetVersion(fd);
   if (version != NULL && strcmp(version->name, "amdgpu") == 0)
      error = drmCommandWrite(fd, DRM_AMDGPU_INFO, &request, sizeof(request));
   drmFreeVersion(version);
   mios_close(fd);
   if (error)
      return error;
   only = calloc(1, sizeof(*only));
   if (only == NULL)
      return -ENOMEM;
   strcpy(only->node, "renderD128");
   only->nodes[DRM_NODE_RENDER] = only->node;
   only->info.vendor_id = 0x1002;
   only->info.device_id = about.device_id;
   only->info.revision_id = about.pci_rev;
   only->device.nodes = only->nodes;
   only->device.available_nodes = 1 << DRM_NODE_RENDER;
   only->device.bustype = DRM_BUS_PCI;
   only->device.businfo.pci = &only->bus;
   only->device.deviceinfo.pci = &only->info;
   *result = &only->device;
   return 0;
}

int
drmGetDevices2(uint32_t flags, drmDevicePtr devices[], int most)
{
   drmDevicePtr device;
   int error = get_device(&device);

   if (error == -ENODEV)
      return 0;
   if (error)
      return error;
   if (devices != NULL && most > 0)
      devices[0] = device;
   else
      free(device);
   return 1;
}

int drmGetDeviceFromDevId(dev_t id, uint32_t flags, drmDevicePtr *device) { return get_device(device); }
int drmGetDevice2(int fd, uint32_t flags, drmDevicePtr *device) { return get_device(device); }

void
drmFreeDevice(drmDevicePtr *device)
{
   if (device != NULL) {
      free(*device);
      *device = NULL;
   }
}

void
drmFreeDevices(drmDevicePtr devices[], int count)
{
   for (int i = 0; devices != NULL && i < count; i++)
      drmFreeDevice(&devices[i]);
}

/* ---- Signals ---- */

int
drmSyncobjCreate(int fd, uint32_t flags, uint32_t *handle)
{
   struct drm_syncobj_create request = {.flags = flags};
   int result = drmIoctl(fd, DRM_IOCTL_SYNCOBJ_CREATE, &request);

   *handle = request.handle;
   return result;
}

int
drmSyncobjDestroy(int fd, uint32_t handle)
{
   struct drm_syncobj_destroy request = {.handle = handle};

   return drmIoctl(fd, DRM_IOCTL_SYNCOBJ_DESTROY, &request);
}

static int
leave(int fd, uint32_t handle, uint32_t flags, int *file)
{
   struct drm_syncobj_handle request = {.handle = handle, .flags = flags, .fd = -1};
   int result = drmIoctl(fd, DRM_IOCTL_SYNCOBJ_HANDLE_TO_FD, &request);

   *file = result == 0 ? request.fd : -1;
   return result;
}

static int
enter(int fd, int file, uint32_t flags, uint32_t *handle)
{
   struct drm_syncobj_handle request = {.handle = *handle, .flags = flags, .fd = file};
   int result = drmIoctl(fd, DRM_IOCTL_SYNCOBJ_FD_TO_HANDLE, &request);

   *handle = request.handle;
   return result;
}

int
drmSyncobjHandleToFD(int fd, uint32_t handle, int *file)
{
   return leave(fd, handle, 0, file);
}

int
drmSyncobjFDToHandle(int fd, int file, uint32_t *handle)
{
   *handle = 0;
   return enter(fd, file, 0, handle);
}

int
drmSyncobjImportSyncFile(int fd, uint32_t handle, int file)
{
   return enter(fd, file, DRM_SYNCOBJ_FD_TO_HANDLE_FLAGS_IMPORT_SYNC_FILE, &handle);
}

int
drmSyncobjExportSyncFile(int fd, uint32_t handle, int *file)
{
   return leave(fd, handle, DRM_SYNCOBJ_HANDLE_TO_FD_FLAGS_EXPORT_SYNC_FILE, file);
}

int
drmSyncobjWait(int fd, uint32_t *handles, unsigned count, int64_t until, unsigned flags,
               uint32_t *first)
{
   struct drm_syncobj_wait request = {
      .handles = (uintptr_t)handles,
      .timeout_nsec = until,
      .count_handles = count,
      .flags = flags,
   };

   if (drmIoctl(fd, DRM_IOCTL_SYNCOBJ_WAIT, &request) < 0)
      return -errno;
   if (first)
      *first = request.first_signaled;
   return 0;
}

static int
change(int fd, unsigned long request, const uint32_t *handles, uint32_t count)
{
   struct drm_syncobj_array array = {.handles = (uintptr_t)handles, .count_handles = count};

   return drmIoctl(fd, request, &array);
}

int
drmSyncobjReset(int fd, const uint32_t *handles, uint32_t count)
{
   return change(fd, DRM_IOCTL_SYNCOBJ_RESET, handles, count);
}

int
drmSyncobjSignal(int fd, const uint32_t *handles, uint32_t count)
{
   return change(fd, DRM_IOCTL_SYNCOBJ_SIGNAL, handles, count);
}

int
drmSyncobjTimelineSignal(int fd, const uint32_t *handles, uint64_t *points, uint32_t count)
{
   struct drm_syncobj_timeline_array array = {
      .handles = (uintptr_t)handles,
      .points = (uintptr_t)points,
      .count_handles = count,
   };

   return drmIoctl(fd, DRM_IOCTL_SYNCOBJ_TIMELINE_SIGNAL, &array);
}

int
drmSyncobjTimelineWait(int fd, uint32_t *handles, uint64_t *points, unsigned count, int64_t until,
                       unsigned flags, uint32_t *first)
{
   struct drm_syncobj_timeline_wait request = {
      .handles = (uintptr_t)handles,
      .points = (uintptr_t)points,
      .timeout_nsec = until,
      .count_handles = count,
      .flags = flags,
   };

   if (drmIoctl(fd, DRM_IOCTL_SYNCOBJ_TIMELINE_WAIT, &request) < 0)
      return -errno;
   if (first)
      *first = request.first_signaled;
   return 0;
}

int
drmSyncobjQuery2(int fd, uint32_t *handles, uint64_t *points, uint32_t count, uint32_t flags)
{
   struct drm_syncobj_timeline_array array = {
      .handles = (uintptr_t)handles,
      .points = (uintptr_t)points,
      .count_handles = count,
      .flags = flags,
   };

   return drmIoctl(fd, DRM_IOCTL_SYNCOBJ_QUERY, &array);
}

int
drmSyncobjQuery(int fd, uint32_t *handles, uint64_t *points, uint32_t count)
{
   return drmSyncobjQuery2(fd, handles, points, count, 0);
}

int
drmSyncobjTransfer(int fd, uint32_t target, uint64_t target_point, uint32_t source,
                   uint64_t source_point, uint32_t flags)
{
   struct drm_syncobj_transfer request = {
      .src_handle = source,
      .dst_handle = target,
      .src_point = source_point,
      .dst_point = target_point,
      .flags = flags,
   };

   return drmIoctl(fd, DRM_IOCTL_SYNCOBJ_TRANSFER, &request);
}
