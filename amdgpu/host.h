/*
 * What goes between the kernel of windrost and the graphics driver, which is a separate file. The
 * same is in kernel/src/radeon.rs: change both, and the version.
 */
#ifndef MIOS_HOST_H
#define MIOS_HOST_H

#define HOST_VERSION 6

#define HOST_WRITE 1
#define HOST_NO_CACHE 2
#define HOST_WRITE_COMBINING 4

/* How many times the card can be open at once. */
#define HOST_MOST_OPEN 4096
/* Among the calls to DRM, two that are not: they are for the files of Unix that some of those give. The
   first one takes its number, and the second one two of them, and adds that of the result. */
#define HOST_CLOSE_FILE 0x100
#define HOST_MERGE_FILES 0x101

#define HOST_FOREVER (~0ULL)
#define HOST_NOTHING (~0ULL)

struct host {
	unsigned long long version;
	/* Where all the memory of the computer is mapped, and where it ends. */
	unsigned long long direct;
	unsigned long long memory_end;
	/* The table of ACPI with the BIOS of the card, if there is one. */
	const void *vfct;
	/* The memory of the screen, which must stay as it is. */
	unsigned long long screen, screen_size;
	/* The bytes of each of its lines. */
	unsigned long long screen_pitch;

	void (*print)(const char *, unsigned long);
	void (*panic)(const char *, unsigned long) __attribute__((noreturn));

	/* Filled with zeros, and aligned to 16. Null if there is none left. */
	void *(*allocate)(unsigned long);
	void (*free)(void *, unsigned long);
	/* Pages in a row, all of them below the limit. HOST_NOTHING if there are none. */
	unsigned long long (*frames)(unsigned long, unsigned long long);
	void (*free_frames)(unsigned long long, unsigned long);
	/* Addresses with nothing behind them. */
	unsigned long long (*reserve)(unsigned long);
	void (*release)(unsigned long long, unsigned long);
	int (*map)(unsigned long long, unsigned long long, unsigned int);
	void (*unmap)(unsigned long long, unsigned long);
	unsigned long long (*translate)(unsigned long long);

	/* Nanoseconds since the start, and since 1970. */
	unsigned long long (*uptime)(void);
	unsigned long long (*date)(void);

	unsigned long long (*thread)(void);
	unsigned int (*processor)(void);
	/* To be called while waiting with interrupts disabled. */
	void (*serve)(void);
	/* Until it is no longer asleep, or until those milliseconds since the start have passed. */
	void (*sleep)(const volatile int *, unsigned long long);
	void (*wake)(const volatile int *);
	int (*spawn)(void (*)(void *), void *);
	void (*exit)(void) __attribute__((noreturn));
	void (*yield)(void);
	/* From one to the other, the thread can use the SSE registers, and nobody else changes them. The second
	   one takes what the first one gives. */
	void *(*start_float)(void);
	void (*end_float)(void *);

	unsigned int (*pci_read)(unsigned int, unsigned int);
	void (*pci_write)(unsigned int, unsigned int, unsigned int);
	/* The function is called with interrupts disabled. Zero if it cannot be. */
	int (*listen)(unsigned int, void (*)(void *), void *);

	/* From and to the memory of the program that has called. Zero if it cannot be. */
	int (*copy_in)(void *, const void *, unsigned long);
	int (*copy_out)(void *, const void *, unsigned long);

	void (*random)(void *, unsigned long);
	/* The size of the file, or zero. It is only copied if it fits. */
	unsigned long (*firmware)(const char *, void *, unsigned long);

	/* Puts a page in what a program shows, called as in `fault`. Zero if there is no memory. */
	int (*show)(unsigned long long, unsigned long long, unsigned long long, unsigned int);
	/* No program sees that page any more. */
	void (*hide)(unsigned long long);
};

struct driver {
	unsigned long long version;
	/* Before anything else. */
	int (*start)(const struct host *);
	/* A hundred times per second, in the interrupt of the clock. */
	void (*tick)(void);
	/* Checks the layer without any card. Zero if everything is right. */
	int (*test)(void);
	/* Whether it knows the card with that maker and model. */
	int (*knows)(unsigned int);
	/* Starts the card in that place of PCI. Zero if it works. Without `with_screen`, the screen stays as
	   the bootloader leaves it, and it only draws. */
	int (*attach)(unsigned int, int with_screen);
	/* Instead of a card, one made only of memory. */
	int (*pretend)(int with_screen);
	/* The widths and heights that the screen can have, with the one it prefers first, and how many there
	   are: none if the screen is not of the driver. */
	unsigned int (*sizes)(unsigned int (*)[2], unsigned int);
	/* Changes the size. Gives where to draw, 32 bits for each pixel with blue first, and the bytes of each
	   line. What it gave before is no longer there, unless it fails: then nothing changes. */
	int (*resize)(unsigned int, unsigned int, unsigned long long *, unsigned int *);
	/* The screen shows what there is in an object that `look` has given: from which byte, the width and the
	   height, which are those of the screen, and the bytes of each line. The object can be forgotten
	   meanwhile. It waits until what was seen before no longer is. With a null one, it shows again what the
	   kernel draws. If it fails, nothing changes. */
	int (*picture)(void *, unsigned long long, unsigned int, unsigned int, unsigned int);
	/* Leaves the card at rest, before turning off or restarting. It cannot be used afterwards. */
	void (*stop)(void);

	/* The errors are those of Unix. Each program that opens the card gives it another number. */
	unsigned int (*open)(unsigned int);
	void (*close)(unsigned int);
	/* The number of the call to DRM, and its data, which is already in the kernel. */
	int (*control)(unsigned int, unsigned int, void *, unsigned long);
	/* What there is at that offset, or null. It has to be forgotten afterwards. */
	void *(*look)(unsigned int, unsigned long long, unsigned long);
	void (*forget)(void *);
	/* The object, how the kernel calls the view, where it starts, its size, the offset, the address
	   that has been touched, and whether it was to write. */
	int (*fault)(void *, unsigned long long, unsigned long long, unsigned long,
	    unsigned long long, unsigned long long, int);
};

#endif
