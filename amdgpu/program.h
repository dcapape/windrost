/*
 * The memory of a program, seen as OpenBSD sees it: only to put pages in what it has mapped.
 */
#ifndef MIOS_PROGRAM_H
#define MIOS_PROGRAM_H

#include <sys/param.h>
#include <uvm/uvm_extern.h>

struct program_pmap {
	/* The first thing: from one the other is found. */
	struct pmap pmap;
	/* What the kernel calls it. */
	unsigned long long view;
};

int port_enter(const char *);
void port_leave(void);

unsigned int program_open(unsigned int);
void program_close(unsigned int);
int program_control(unsigned int, unsigned int, void *, unsigned long);
void *program_look(unsigned int, unsigned long long, unsigned long);
void program_forget(void *);
int program_fault(void *, unsigned long long, unsigned long long, unsigned long,
    unsigned long long, unsigned long long, int);

/* A card made only of memory, to check all this. Zero if it is there. */
int pretend_card(int with_screen);

/* That the sums of several threads do not get mixed. Zero if they do not. */
int check_float(void);
/* The sums for the modes of the screen of a Ryzen 6000. Zero if they are right. */
int check_modes(void);

struct drm_device;
int pretend_screen(struct drm_device *);

int screen_start(struct drm_device *);
unsigned int screen_sizes(unsigned int (*)[2], unsigned int);
int screen_set(unsigned int, unsigned int, unsigned long long *, unsigned int *);
int screen_picture(void *, unsigned long long, unsigned int, unsigned int, unsigned int);

#endif
