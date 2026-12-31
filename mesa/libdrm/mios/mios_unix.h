/*
 * What RADV and libdrm expect of Unix, for windrost. The descriptors are only numbers: from
 * MIOS_CARDS on they are the card, which each program opens only once, and from MIOS_FILES on the
 * files with a signal that the driver gives.
 */
#ifndef MIOS_UNIX_H
#define MIOS_UNIX_H

#include <errno.h>
#include <fcntl.h>
#include <io.h>
#include <stdint.h>
#include <stdio.h>
#include <sys/types.h>

#ifdef __cplusplus
extern "C" {
#endif

#define MIOS_CARDS 0x10000
#define MIOS_FILES 0x20000

/* Another number for the card. Any name is that of the only one. */
int mios_open(const char *path);
/* The card, or any other file. */
int mios_open_any(const char *path, int flags, ...);
int mios_dup(int fd);
int mios_close(int fd);
int mios_ioctl(int fd, unsigned long request, void *data);
void *mios_mmap(void *address, size_t size, int protection, int flags, int fd, int64_t offset);
int mios_munmap(void *address, size_t size);
/* Until the signal of the file is given. The time is in milliseconds. */
int mios_wait(int fd, int timeout);

#ifdef __cplusplus
}
#endif

typedef int gid_t;

#define _SC_PAGESIZE 30
#define sysconf(what) 4096
#define getpagesize() 4096
/* There are no names of files behind the descriptors. */
#define readlink(path, name, size) (-1)

#ifndef O_CLOEXEC
#define O_CLOEXEC 0
#endif
#ifndef F_DUPFD_CLOEXEC
#define F_DUPFD_CLOEXEC 1030
#endif

/* Not in C++: its files also have functions with these names. */
#ifndef __cplusplus
#define open(...) mios_open_any(__VA_ARGS__, 0)
#define close(fd) mios_close(fd)
#define fcntl(fd, command, from) mios_dup(fd)
#endif

#endif
