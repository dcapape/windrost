/* The pretend chip of the check, in pretend_chip.c. */
#ifndef MIOS_CHIP_H
#define MIOS_CHIP_H

/* The table of ACPI with its BIOS, for that place of PCI. */
const void *chip_bios(int bus, int device, int function);
/* The place of the one that such a table is for. */
unsigned int chip_place(const void *table);
/* Where its memory, its registers and its doorbells are, and the size of the first one. */
void chip_start(unsigned long long at, unsigned long long size, unsigned long long registers_at,
    unsigned long long bells_at);
/* Whom it interrupts. */
void chip_listen(void (*function)(void *), void *argument);
void chip_describe(void);
int chip_may_rest(void);

#endif
