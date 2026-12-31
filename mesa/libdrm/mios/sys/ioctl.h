#pragma once
#include "../mios_unix.h"
#define ioctl(fd, request, data) mios_ioctl(fd, request, data)
