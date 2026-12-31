/*
 * What a program does with the card: the same calls to DRM as in Linux, but they arrive through those
 * of windrost. Each time that a program opens the card has its number, which is the `minor` of OpenBSD.
 */
#include "program.h"

#include <sys/systm.h>
#include <sys/conf.h>
#include <sys/fcntl.h>
#include <sys/file.h>
#include <sys/filedesc.h>
#include <sys/malloc.h>
#include <sys/syslimits.h>
#include <sys/device.h>
#include <sys/ioccom.h>
#include <sys/proc.h>
#include <uvm/uvm_fault.h>

#include <drm/drm_device.h>
#include <drm/drm_drv.h>
#include <drm/drm_file.h>
#include <drm/drm_gem.h>
#include <drm/drm_ioctl.h>
#include <linux/dma-fence.h>
#include <linux/dma-fence-array.h>
#include <linux/file.h>
#include <linux/slab.h>
#include <linux/sync_file.h>

#include "host.h"

int drmopen(dev_t, int, int, struct proc *);
int drmclose(dev_t, int, int, struct proc *);
int drmioctl(dev_t, u_long, caddr_t, int, struct proc *);
struct drm_device *drm_get_device_from_kdev(dev_t);
struct drm_file *drm_find_file_by_minor(struct drm_device *, int);

#define RENDER 128
#define PLACE(number) makedev(0, RENDER | (number) << 8)

/* ---- Files of Unix, only for the signals that are passed from one queue to another ---- */

#define MOST_FILES 1024
/* Given, but still without its file. */
#define PROMISED ((struct file *)1)

struct program_files {
	/* What the driver looks at. */
	struct filedesc base;
	struct file *files[MOST_FILES];
};

static struct program_files *opened[HOST_MOST_OPEN];

static struct program_files *
files_of(struct filedesc *base)
{
	return (struct program_files *)base;
}

struct file *
fnew(struct proc *p)
{
	struct file *file = malloc(sizeof(*file), M_DEVBUF, M_WAITOK | M_ZERO);

	mtx_init(&file->f_mtx, IPL_NONE);
	file->f_count = 1;
	return file;
}

int
fdrop(struct file *file, struct proc *p)
{
	int error = file->f_ops != NULL ? (*file->f_ops->fo_close)(file, p) : 0;

	free(file, M_DEVBUF, sizeof(*file));
	return error;
}

void vfs_stall_barrier(void) {}

int
fdalloc(struct proc *p, int from, int *result)
{
	struct program_files *files = files_of(p->p_fd);
	int fd;

	for (fd = from; files != NULL && fd < MOST_FILES; fd++) {
		if (files->files[fd] == NULL) {
			files->files[fd] = PROMISED;
			*result = fd;
			return 0;
		}
	}
	return EMFILE;
}

static struct file *
change_file(struct filedesc *base, int fd, struct file *file)
{
	struct file *old;

	mtx_enter(&base->fd_fplock);
	old = files_of(base)->files[fd];
	files_of(base)->files[fd] = file;
	mtx_leave(&base->fd_fplock);
	return old == PROMISED ? NULL : old;
}

void fdinsert(struct filedesc *base, int fd, int flags, struct file *file) { change_file(base, fd, file); }
void fdremove(struct filedesc *base, int fd) { change_file(base, fd, NULL); }

struct file *
fd_getfile(struct filedesc *base, int fd)
{
	struct file *file = NULL;

	if (base == NULL || fd < 0 || fd >= MOST_FILES)
		return NULL;
	mtx_enter(&base->fd_fplock);
	file = files_of(base)->files[fd];
	if (file == PROMISED)
		file = NULL;
	if (file != NULL)
		FREF(file);
	mtx_leave(&base->fd_fplock);
	return file;
}

static int
close_file(struct program_files *files, int fd)
{
	struct file *file;

	if (fd < 0 || fd >= MOST_FILES)
		return EBADF;
	file = fd_getfile(&files->base, fd);
	if (file == NULL)
		return EBADF;
	/* Of two that close it at once, only one takes it out. */
	if (change_file(&files->base, fd, NULL) == file)
		FRELE(file, curproc);
	FRELE(file, curproc);
	return 0;
}

/* Adds what is left to wait for, and never an array: they cannot be inside another one. */
static int
add_fences(struct dma_fence **all, int count, struct dma_fence *fence)
{
	struct dma_fence_array *array = to_dma_fence_array(fence);
	int i, inside = array != NULL ? array->num_fences : 1;

	for (i = 0; i < inside; i++) {
		struct dma_fence *one = array != NULL ? array->fences[i] : fence;

		if (!dma_fence_is_signaled(one))
			all[count++] = dma_fence_get(one);
	}
	return count;
}

static int
fences_in(struct dma_fence *fence)
{
	struct dma_fence_array *array = to_dma_fence_array(fence);

	return array != NULL ? array->num_fences : 1;
}

/* A signal that is given when both of them are. */
static struct dma_fence *
merge(struct dma_fence *one, struct dma_fence *other)
{
	struct dma_fence **all, *result;
	struct dma_fence_array *array;
	int count;

	all = kcalloc(fences_in(one) + fences_in(other), sizeof(*all), GFP_KERNEL);
	if (all == NULL)
		return NULL;
	count = add_fences(all, 0, one);
	count = add_fences(all, count, other);
	if (count < 2) {
		result = count == 0 ? dma_fence_get_stub() : all[0];
		kfree(all);
		return result;
	}
	array = dma_fence_array_create(count, all, dma_fence_context_alloc(1), 1, false);
	if (array != NULL)
		return &array->base;
	while (count > 0)
		dma_fence_put(all[--count]);
	kfree(all);
	return NULL;
}

static int
merge_files(int *files)
{
	struct dma_fence *one = sync_file_get_fence(files[0]);
	struct dma_fence *other = sync_file_get_fence(files[1]);
	struct dma_fence *both = NULL;
	struct sync_file *result;
	int fd, error = EBADF;

	if (one != NULL && other != NULL) {
		error = ENOMEM;
		both = merge(one, other);
	}
	if (both != NULL) {
		error = EMFILE;
		fd = get_unused_fd_flags(O_CLOEXEC);
		if (fd >= 0) {
			result = sync_file_create(both);
			fd_install(fd, result->file);
			files[2] = fd;
			error = 0;
		}
	}
	dma_fence_put(both);
	dma_fence_put(other);
	dma_fence_put(one);
	return error;
}

/* ---- The card ---- */

/* Nobody shares these objects: there is nothing to unlock. */
void
uvmfault_unlockall(struct uvm_faultinfo *ufi, struct vm_amap *amap, struct uvm_object *object)
{
}

unsigned int
program_open(unsigned int number)
{
	struct program_files *files;
	int error;

	if (number >= HOST_MOST_OPEN || !port_enter("open"))
		return EBUSY;
	error = drmopen(PLACE(number), 0, 0, curproc);
	if (error == 0) {
		files = malloc(sizeof(*files), M_DEVBUF, M_WAITOK | M_ZERO);
		rw_init(&files->base.fd_lock, "files");
		mtx_init(&files->base.fd_fplock, IPL_NONE);
		opened[number] = files;
	}
	port_leave();
	return error;
}

void
program_close(unsigned int number)
{
	struct program_files *files = opened[number];
	int fd;

	/* The kernel calls from a thread of its own: there is always room for it. */
	if (!port_enter("close"))
		panic("too many threads: close");
	for (fd = 0; fd < MOST_FILES; fd++)
		(void)close_file(files, fd);
	(void)drmclose(PLACE(number), 0, 0, curproc);
	opened[number] = NULL;
	free(files, M_DEVBUF, sizeof(*files));
	port_leave();
}

/* The ones that share memory with other programs through files of Unix. */
static int
needs_files(unsigned int number)
{
	switch (number) {
	case DRM_IOCTL_NR(DRM_IOCTL_PRIME_HANDLE_TO_FD):
	case DRM_IOCTL_NR(DRM_IOCTL_PRIME_FD_TO_HANDLE):
	case DRM_IOCTL_NR(DRM_IOCTL_SYNCOBJ_EVENTFD):
		return 1;
	}
	return 0;
}

/* The screen is of the kernel. */
static int
changes_screen(unsigned int number)
{
	switch (number) {
	case DRM_IOCTL_NR(DRM_IOCTL_MODE_GETRESOURCES) ... DRM_IOCTL_NR(DRM_IOCTL_MODE_DESTROYPROPBLOB):
	case DRM_IOCTL_NR(DRM_IOCTL_MODE_CREATE_LEASE) ... DRM_IOCTL_NR(DRM_IOCTL_MODE_REVOKE_LEASE):
	case DRM_IOCTL_NR(DRM_IOCTL_MODE_GETFB2):
	case DRM_IOCTL_NR(DRM_IOCTL_MODE_CLOSEFB):
		return 1;
	}
	return 0;
}

int
program_control(unsigned int file, unsigned int number, void *data, unsigned long size)
{
	int error;

	if (number > HOST_MERGE_FILES || size > IOCPARM_MASK || needs_files(number) ||
	    changes_screen(number))
		return EINVAL;
	if (!port_enter("ioctl"))
		return EBUSY;
	curproc->p_fd = &opened[file]->base;
	if (number == HOST_CLOSE_FILE)
		error = size == sizeof(int) ? close_file(opened[file], *(int *)data) : EINVAL;
	else if (number == HOST_MERGE_FILES)
		error = size == 3 * sizeof(int) ? merge_files(data) : EINVAL;
	else
		error = drmioctl(PLACE(file), _IOC(IOC_INOUT, 'd', number, size), data, 0, curproc);
	port_leave();
	return error < 0 ? EINTR : error;
}

/* The object that the driver has put at that offset, for as long as the program shows it. */
void *
program_look(unsigned int number, unsigned long long offset, unsigned long size)
{
	struct drm_device *dev = drm_get_device_from_kdev(PLACE(number));
	struct uvm_object *object = NULL;
	struct drm_file *file;

	if (dev == NULL || dev->driver->mmap == NULL || !port_enter("mmap"))
		return NULL;
	mutex_lock(&dev->filelist_mutex);
	file = drm_find_file_by_minor(dev, minor(PLACE(number)));
	mutex_unlock(&dev->filelist_mutex);
	/* The kernel keeps it open while this lasts. */
	if (file != NULL)
		object = dev->driver->mmap(file->filp, PROT_READ | PROT_WRITE, offset, size);
	port_leave();
	return object;
}

void
program_forget(void *what)
{
	struct uvm_object *object = what;

	if (!port_enter("munmap"))
		panic("too many threads: munmap");
	object->pgops->pgo_detach(object);
	port_leave();
}

/* Puts the page that the program has touched, and some of those that follow. */
int
program_fault(void *what, unsigned long long view, unsigned long long start, unsigned long size,
    unsigned long long offset, unsigned long long address, int writing)
{
	struct uvm_object *object = what;
	struct program_pmap memory = { .view = view };
	struct vm_map map = { .pmap = &memory.pmap };
	struct vm_map_entry entry = {
		.start = start,
		.end = start + size,
		.offset = offset,
		.protection = PROT_READ | PROT_WRITE,
		.max_protection = PROT_READ | PROT_WRITE,
		.object.uvm_obj = object,
	};
	struct uvm_faultinfo info = {
		.orig_map = &map,
		.map = &map,
		.orig_rvaddr = address,
		.orig_size = PAGE_SIZE,
		.entry = &entry,
		.size = PAGE_SIZE,
	};
	int error;

	if (!port_enter("fault"))
		return EBUSY;
	error = object->pgops->pgo_fault(&info, address, NULL, 1, 0, VM_FAULT_INVALID,
	    writing ? PROT_WRITE : PROT_READ, 0);
	port_leave();
	/* The program touches it again, and that is another attempt. */
	return error == ERESTART ? 0 : error;
}
