#pragma once
#include "../mios_unix.h"
#define PROT_NONE 0
#define PROT_READ 1
#define PROT_WRITE 2
#define MAP_SHARED 1
#define MAP_PRIVATE 2
#define MAP_FIXED 0x10
#define MAP_ANONYMOUS 0x20
#define MAP_FAILED ((void *)-1)
#define mmap(address, size, protection, flags, fd, offset) \
   mios_mmap(address, size, protection, flags, fd, offset)
#define munmap(address, size) mios_munmap(address, size)
