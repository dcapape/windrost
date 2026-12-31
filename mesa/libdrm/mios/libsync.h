/* The same functions as the `libsync.h` of libdrm. */
#pragma once
#include "mios_unix.h"
#include <stdbool.h>

#ifdef __cplusplus
extern "C" {
#endif

/* A file with both signals, or -1. */
int mios_merge(int one, int other);

#ifdef __cplusplus
}
#endif

static inline bool
sync_valid_fd(int fd)
{
   return fd >= MIOS_FILES;
}

static inline int
sync_wait(int fd, int timeout)
{
   return mios_wait(fd, timeout);
}

static inline int
sync_merge(const char *name, int one, int other)
{
   return mios_merge(one, other);
}

static inline int
sync_accumulate(const char *name, int *all, int other)
{
   int both;

   if (*all < 0) {
      *all = mios_dup(other);
      return *all < 0 ? -1 : 0;
   }
   both = mios_merge(*all, other);
   if (both < 0)
      return both;
   mios_close(*all);
   *all = both;
   return 0;
}
