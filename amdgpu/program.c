/*
 * What a program does with the card: the same calls to DRM as in Linux, but they arrive through those
 * of mi-os. Each time that a program opens the card has its number, which is the `minor` of OpenBSD.
 */
#include "program.h"

#include <sys/systm.h>
#include <sys/conf.h>
#include <sys/device.h>
#include <sys/ioccom.h>
#include <sys/proc.h>
#include <uvm/uvm_fault.h>

#include <drm/drm_device.h>
#include <drm/drm_drv.h>
#include <drm/drm_file.h>
#include <drm/drm_gem.h>
#include <drm/drm_ioctl.h>

int drmopen(dev_t, int, int, struct proc *);
int drmclose(dev_t, int, int, struct proc *);
int drmioctl(dev_t, u_long, caddr_t, int, struct proc *);
struct drm_device *drm_get_device_from_kdev(dev_t);
struct drm_file *drm_find_file_by_minor(struct drm_device *, int);

#define RENDER 128
#define PLACE(number) makedev(0, RENDER | (number) << 8)

/* Nobody shares these objects: there is nothing to unlock. */
void
uvmfault_unlockall(struct uvm_faultinfo *ufi, struct vm_amap *amap, struct uvm_object *object)
{
}

unsigned int
program_open(unsigned int number)
{
	int error;

	if (!port_enter("open"))
		return EBUSY;
	error = drmopen(PLACE(number), 0, 0, curproc);
	port_leave();
	return error;
}

void
program_close(unsigned int number)
{
	/* The kernel calls from a thread of its own: there is always room for it. */
	if (!port_enter("close"))
		panic("too many threads: close");
	(void)drmclose(PLACE(number), 0, 0, curproc);
	port_leave();
}

/* The ones that give out files of Unix, which do not exist here. */
static int
needs_files(unsigned int number)
{
	switch (number) {
	case DRM_IOCTL_NR(DRM_IOCTL_PRIME_HANDLE_TO_FD):
	case DRM_IOCTL_NR(DRM_IOCTL_PRIME_FD_TO_HANDLE):
	case DRM_IOCTL_NR(DRM_IOCTL_SYNCOBJ_HANDLE_TO_FD):
	case DRM_IOCTL_NR(DRM_IOCTL_SYNCOBJ_FD_TO_HANDLE):
	case DRM_IOCTL_NR(DRM_IOCTL_SYNCOBJ_EVENTFD):
		return 1;
	}
	return 0;
}

int
program_control(unsigned int file, unsigned int number, void *data, unsigned long size)
{
	int error;

	if (number > 0xff || size > IOCPARM_MASK || needs_files(number))
		return EINVAL;
	if (!port_enter("ioctl"))
		return EBUSY;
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
