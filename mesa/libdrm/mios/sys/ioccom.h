/* How the numbers of the calls are made, as in the driver. */
#pragma once
#define IOC_VOID 0x20000000UL
#define IOC_OUT 0x40000000UL
#define IOC_IN 0x80000000UL
#define IOC_INOUT (IOC_IN | IOC_OUT)
#define IOCPARM_MASK 0x1fff
#define _IOC(direction, group, number, size) \
   ((direction) | (((size) & IOCPARM_MASK) << 16) | ((group) << 8) | (number))
#define _IO(group, number) _IOC(IOC_VOID, group, number, 0)
#define _IOR(group, number, type) _IOC(IOC_OUT, group, number, sizeof(type))
#define _IOW(group, number, type) _IOC(IOC_IN, group, number, sizeof(type))
#define _IOWR(group, number, type) _IOC(IOC_INOUT, group, number, sizeof(type))
