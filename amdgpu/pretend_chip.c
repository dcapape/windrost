/*
 * What `amdgpu` finds behind the card when it starts, for the check: a Ryzen 6000 made only of memory. It
 * has the list of its blocks, a BIOS, and the two processors that answer to the driver before anything can
 * be drawn: the one that checks the firmware (PSP) and the one of the energy (SMU).
 *
 * It answers while the driver waits. It reaches the memory as the real one does, through the table of
 * pages that the driver has written: if that one is wrong, it does not answer.
 */
#include <sys/param.h>
#include <sys/systm.h>
#include <sys/kthread.h>
#include <linux/kernel.h>
#include <linux/string.h>
#include "discovery.h"
#include "soc15_hw_ip.h"
#include "yellow_carp_offset.h"
#include "psp_gfx_if.h"
#include "v10_structs.h"
#include "atomfirmware.h"
#include "host.h"
#include "chip.h"

extern const struct host *host;
extern void (*port_waiting)(void);

/* Where the driver sees the memory of the card. */
#define SEEN_AT 0xf400000000ULL
#define ENTRY_PLACE 0xfffffffff000ULL

static volatile u32 *registers;
static char *memory, *direct;
static volatile u32 *bells;
static u64 memory_at, memory_size;
static struct { u32 commands, messages, packets, copies, interrupts, lost; } count;

/* ---- Registers: the block, its base, and the number in its headers ---- */

#define REG(block, base, number) (block##_BASE.instance[0].segment[base] + (number))
#define PSP(number) REG(MP0, 0, 0x40 + (number))
#define SMU(number) REG(MP1, 0, 0x240 + (number))
#define PSP_READY 0x80000000

#define FB_OFFSET REG(GC, 0, 0x16e7)
#define FB_BASE REG(GC, 0, 0x16fc)
#define FB_TOP REG(GC, 0, 0x16fd)
#define TABLE REG(GC, 0, 0x1667)
#define TABLE_START REG(GC, 0, 0x1687)
#define TABLE_END REG(GC, 0, 0x16a7)
#define HQD(number) REG(GC, 0, 0x1fab + (number))
#define MANAGER_INTERRUPT REG(GC, 0, 0x1e55)
#define SDMA(number) REG(SDMA0, 0, number)
#define VIDEO(number) REG(VCN, 1, number)
#define PHOTO(number) REG(VCN, 0, number)
#define SCREEN(number) REG(DCN, 2, number)
#define IH(number) REG(OSSSYS, 0, number)

/* ---- Its memory ---- */

/* What there is at an address of the card, seen by one of its users, or null. The first one is the driver, with
   a single table. The others are the programs, with four, one inside another. */
static void *
reach(int user, u64 address, unsigned int size)
{
	u64 start, end, entry, table, page = address >> 12;
	int shift;

	if (user == 0 && address >= SEEN_AT && address + size <= SEEN_AT + memory_size)
		return memory + (address - SEEN_AT);
	table = ((u64)registers[TABLE + user * 2 + 1] << 32 | registers[TABLE + user * 2]) & ENTRY_PLACE;
	if (table < memory_at || table >= memory_at + memory_size || (address & 4095) + size > 4096)
		return NULL;
	if (user == 0) {
		start = (u64)registers[TABLE_START + 1] << 32 | registers[TABLE_START];
		end = (u64)registers[TABLE_END + 1] << 32 | registers[TABLE_END];
		if (page < start || page > end)
			return NULL;
		entry = *(u64 *)(direct + table + (page - start) * 8);
		return entry & 1 ? direct + (entry & ENTRY_PLACE) + (address & 4095) : NULL;
	}
	for (shift = 27; shift >= 0; shift -= 9) {
		entry = *(u64 *)(direct + table + (page >> shift & 511) * 8);
		if (!(entry & 1))
			return NULL;
		table = entry & ENTRY_PLACE;
		/* A large piece, all together. */
		if (shift == 0 || entry & 1ULL << 54)
			return direct + table + (address & ((4096ULL << shift) - 1));
	}
	return NULL;
}

static void
lost(const char *what, int user, u64 address)
{
	if (count.lost++ < 8)
		printf("chip: %s: nothing at %llx for %d\n", what, address, user);
}

static u32
look(int user, u64 address)
{
	u32 *at = reach(user, address, 4);

	if (at == NULL) {
		lost("read", user, address);
		return 0;
	}
	return *at;
}

static void
put(int user, u64 address, u32 value)
{
	u32 *at = reach(user, address, 4);

	if (at == NULL)
		lost("write", user, address);
	else
		*at = value;
}

/* From one place to another, or the same value everywhere. */
static void
copy(int user, u64 to, u64 from, u64 size, const u32 *value)
{
	count.copies++;
	while (size > 0) {
		unsigned int piece = min3(size, 4096 - (to & 4095), value ? 4096 : 4096 - (from & 4095));
		void *target = reach(user, to, piece), *source = value ? NULL : reach(user, from, piece);

		if (target == NULL || (value == NULL && source == NULL)) {
			lost("copy", user, target == NULL ? to : from);
			return;
		}
		if (value != NULL)
			memset32(target, *value, piece / 4);
		else
			memmove(target, source, piece);
		to += piece;
		from += piece;
		size -= piece;
	}
}

struct amdgpu_device;
void openbsd_amdgpu_device_vram_access(struct amdgpu_device *, loff_t, void *, size_t, bool);

void
amdgpu_device_vram_access(struct amdgpu_device *adev, loff_t at, void *data, size_t size, bool write)
{
	if (memory == NULL)
		openbsd_amdgpu_device_vram_access(adev, at, data, size, write);
	else if (write)
		memcpy(memory + at, data, size);
	else
		memcpy(data, memory + at, size);
}

/* The registers that are further away: only those that somebody has written. */
static struct { u32 at, value; } far[2048];
u32 openbsd_amdgpu_device_indirect_rreg(struct amdgpu_device *, u32);
void openbsd_amdgpu_device_indirect_wreg(struct amdgpu_device *, u32, u32);

static u32 *
find_far(u32 at)
{
	int i;

	for (i = at / 4 % nitems(far); far[i].at != at; i = (i + 1) % nitems(far)) {
		if (far[i].at != 0)
			continue;
		if (atomic_cas_uint(&far[i].at, 0, at) == 0)
			break;
		i--;
	}
	return &far[i].value;
}

u32
amdgpu_device_indirect_rreg(struct amdgpu_device *adev, u32 at)
{
	return memory == NULL ? openbsd_amdgpu_device_indirect_rreg(adev, at) : *find_far(at);
}

void
amdgpu_device_indirect_wreg(struct amdgpu_device *adev, u32 at, u32 value)
{
	if (memory == NULL)
		openbsd_amdgpu_device_indirect_wreg(adev, at, value);
	else
		*find_far(at) = value;
}

/* ---- Its processors ---- */

static void
answer_psp(void)
{
	static u32 done;
	u64 ring = (u64)registers[PSP(70)] << 32 | registers[PSP(69)];
	u32 words = registers[PSP(71)] / 4;
	u32 mailbox = registers[PSP(64)];

	if (!(mailbox & PSP_READY)) {
		/* A ring to create, or to destroy. */
		done = 0;
		registers[PSP(67)] = 0;
		registers[PSP(64)] = PSP_READY;
		return;
	}
	while (words != 0 && done != registers[PSP(67)]) {
		struct psp_gfx_rb_frame *frame = reach(0, ring + done * 4, sizeof(*frame));
		struct psp_gfx_cmd_resp *command;
		u32 *fence;

		done = (done + sizeof(*frame) / 4) % words;
		if (frame == NULL) {
			lost("frame", 0, ring);
			continue;
		}
		command = reach(0, (u64)frame->cmd_buf_addr_hi << 32 | frame->cmd_buf_addr_lo, sizeof(*command));
		fence = reach(0, (u64)frame->fence_addr_hi << 32 | frame->fence_addr_lo, 4);
		if (command == NULL || fence == NULL) {
			lost("command", 0, (u64)frame->cmd_buf_addr_hi << 32 | frame->cmd_buf_addr_lo);
			continue;
		}
		command->resp.status = 0;
		command->resp.session_id = 1;
		if (command->cmd_id == GFX_CMD_ID_LOAD_TOC)
			command->resp.tmr_size = 4 << 20;
		count.commands++;
		wmb();
		*fence = frame->fence_value;
	}
}

/* Whether it may turn off the part that draws, which the driver has to say. */
static int may_rest;

int
chip_may_rest(void)
{
	return READ_ONCE(may_rest);
}

static void
answer_smu(void)
{
	/* `PPSMC_MSG_AllowGfxOff` and the opposite one. */
	enum { ALLOW_REST = 0x19, FORBID_REST };

	if (registers[SMU(90)] != 0 || registers[SMU(66)] == 0)
		return;
	count.messages++;
	if (registers[SMU(66)] == ALLOW_REST || registers[SMU(66)] == FORBID_REST)
		WRITE_ONCE(may_rest, registers[SMU(66)] == ALLOW_REST);
	registers[SMU(66)] = 0;
	wmb();
	registers[SMU(90)] = 1;
}

/* ---- Its queues ---- */

enum { DRAWS = 1, COPIES };

struct queue {
	int kind;
	/* Where its orders are, and how many words fit. */
	u64 orders;
	u32 words;
	/* Where the driver says how far it has written, and where it is told how far they have been read. */
	u32 bell;
	u64 report;
	u64 done;
	/* How it is called in the interrupts. */
	u32 number;
	int stuck;
};

/* The first two are the one that manages the others, and the one that copies. */
static struct queue queues[24];

/* A piece of a queue, or one that it calls. */
struct orders {
	int user;
	u64 at;
	u32 words;
	u64 next, end;
};

static u32
word(struct orders *orders)
{
	return look(orders->user, orders->at + orders->next++ % orders->words * 4);
}

static u64
address(struct orders *orders)
{
	u32 low = word(orders);
	return (u64)word(orders) << 32 | low;
}

/* Adds one to the ring of interrupts. */
static bool pending;

static void
interrupt(u32 client, u32 source, u32 ring)
{
	u32 control = registers[IH(0x80)];
	u32 size = 4U << (control >> 1 & 31), at = registers[IH(0x84)] & (size - 1);
	u64 place = ((u64)registers[IH(0x82)] << 40 | (u64)registers[IH(0x81)] << 8) + at;
	/* The place is that of the computer, or that of the card. */
	u32 *entry = control >> 28 == 1 ? (u32 *)(direct + place) : reach(0, place, 32);

	if (!(control & 1))
		return;
	if (entry == NULL) {
		lost("interrupt", 0, place);
		return;
	}
	memset(entry, 0, 32);
	entry[0] = client | source << 8 | ring << 16;
	wmb();
	registers[IH(0x84)] = (at + 32) & (size - 1);
	put(0, (u64)registers[IH(0x85)] << 32 | registers[IH(0x86)], registers[IH(0x84)]);
	count.interrupts++;
	pending = true;
}

static struct queue *
find_queue(u32 bell)
{
	int i;

	for (i = 2; i < nitems(queues); i++) {
		if (queues[i].kind != 0 && queues[i].bell == bell)
			return &queues[i];
	}
	for (i = 2; bell != 0 && i < nitems(queues); i++) {
		if (queues[i].kind == 0)
			return &queues[i];
	}
	return NULL;
}

/* A new queue, which the driver describes in its memory. */
static void
open_queue(u32 what, u32 bell, u64 described, u64 written)
{
	struct queue *queue = find_queue(bell);
	bool graphics = (what >> 26 & 7) == 4;
	u32 user = graphics ? 0 : (what >> 18 & 1) + 1;

	if (queue == NULL || reach(0, described, 2048) == NULL) {
		lost("queue", 0, described);
		return;
	}
	memset(queue, 0, sizeof(*queue));
	queue->bell = bell;
	queue->number = (what >> 16 & 3) | user << 2 | (what >> 13 & 7) << 4;
	if (graphics) {
		struct v10_gfx_mqd *mqd = reach(0, described, 2048);
		queue->orders = ((u64)mqd->cp_gfx_hqd_base_hi << 32 | mqd->cp_gfx_hqd_base) << 8;
		queue->words = 2U << (mqd->cp_gfx_hqd_cntl & 63);
		queue->report = (u64)mqd->cp_gfx_hqd_rptr_addr_hi << 32 | mqd->cp_gfx_hqd_rptr_addr;
	} else {
		struct v10_compute_mqd *mqd = reach(0, described, 2048);
		queue->orders = ((u64)mqd->cp_hqd_pq_base_hi << 32 | mqd->cp_hqd_pq_base_lo) << 8;
		queue->words = 2U << (mqd->cp_hqd_pq_control & 63);
		queue->report = (u64)mqd->cp_hqd_pq_rptr_report_addr_hi << 32 |
		    mqd->cp_hqd_pq_rptr_report_addr_lo;
	}
	*(volatile u64 *)&bells[bell] = look(0, written);
	queue->kind = DRAWS;
}

/* Its bell forgets how far it was, for when it is opened again. */
static void
close_queue(struct queue *queue)
{
	if (queue->kind != 0)
		*(volatile u64 *)&bells[queue->bell] = 0;
	queue->kind = 0;
}

/* The two that the driver describes in registers. */
static void
open_first_queues(void)
{
	struct queue *manager = &queues[0], *copier = &queues[1];

	if (registers[HQD(0)] != 1) {
		close_queue(manager);
	} else if (manager->kind == 0) {
		manager->orders = ((u64)registers[HQD(7)] << 32 | registers[HQD(6)]) << 8;
		manager->report = (u64)registers[HQD(10)] << 32 | registers[HQD(9)];
		manager->words = 2U << (registers[HQD(15)] & 63);
		manager->bell = registers[HQD(13)] >> 2 & 0x3ffffff;
		manager->done = 0;
		manager->number = 1 | 2 << 2;
		manager->kind = DRAWS;
	}
	if (!(registers[SDMA(0x80)] & 1) || registers[SDMA(0x2a)] & 1) {
		close_queue(copier);
	} else if (copier->kind == 0) {
		copier->orders = ((u64)registers[SDMA(0x82)] << 32 | registers[SDMA(0x81)]) << 8;
		copier->report = (u64)registers[SDMA(0x88)] << 32 | registers[SDMA(0x89)];
		copier->words = 1U << (registers[SDMA(0x80)] >> 1 & 31);
		copier->bell = registers[SDMA(0xab)] >> 2 & 0x3ffffff;
		copier->done = registers[SDMA(0x85)] / 4;
		copier->kind = COPIES;
	}
}

static bool
reached(u32 value, u32 how, u32 wanted, u32 mask)
{
	value &= mask;
	return how == 3 ? value == wanted : how == 5 ? value >= wanted : how == 6 ? value > wanted : true;
}

/* Those of the part that draws: it does everything but drawing. False if it has to wait. */
static bool
draw(struct queue *queue, struct orders *orders)
{
	while (orders->next < orders->end) {
		u64 start = orders->next, after, to;
		u32 header = word(orders), code = header >> 8 & 255, count_of = (header >> 16 & 0x3fff) + 1;
		u32 first, value, i;

		if (header >> 30 != 3 || (code == 0x10 && count_of == 0x4000))
			continue;
		count.packets++;
		after = orders->next + count_of;
		switch (code) {
		case 0x22:	/* Only if something is not zero. */
			to = address(orders);
			(void)word(orders);
			value = word(orders);
			if (look(orders->user, to & ~3ULL) == 0)
				after += value;
			break;
		case 0x37:	/* Writes what comes next. */
			first = word(orders);
			to = address(orders);
			for (i = 3; i < count_of; i++) {
				value = word(orders);
				if ((first >> 8 & 15) != 0)
					put(orders->user, to, value);
				else if (to == MANAGER_INTERRUPT)
					interrupt(0x14, 178, queue->number);
				else
					registers[to & 0x1ffff] = value;
				if (!(first >> 16 & 1))
					to += (first >> 8 & 15) == 0 ? 1 : 4;
			}
			break;
		case 0x3c:	/* Waits. Registers are always as it wants. */
			first = word(orders);
			to = address(orders);
			value = word(orders);
			if (first >> 4 & 1 &&
			    !reached(look(orders->user, to & ~3ULL), first & 7, value, word(orders))) {
				orders->next = start;
				return false;
			}
			break;
		case 0x33:
		case 0x3f: {	/* More orders, somewhere else. */
			struct orders more = {};
			to = address(orders) & ~3ULL;
			value = word(orders);
			more.at = to;
			more.words = more.end = value & 0xfffff;
			more.user = value >> 24 & 15;
			if (more.words != 0)
				(void)draw(queue, &more);
			break;
		}
		case 0x40:	/* From a register or memory to another one. */
			first = word(orders);
			to = address(orders);
			value = (first & 15) == 0 ? registers[to & 0x1ffff] : (first & 15) == 5 ? to :
			    (first & 15) == 9 ? host->uptime() / 10 : look(orders->user, to);
			to = address(orders);
			if ((first >> 8 & 15) == 0)
				registers[to & 0x1ffff] = value;
			else
				put(orders->user, to, value);
			break;
		case 0x49:	/* Once everything before is done, says so. */
			(void)word(orders);
			first = word(orders);
			to = address(orders);
			if (first >> 29 == 1 || first >> 29 == 2)
				put(orders->user, to, word(orders));
			if (first >> 29 == 2)
				put(orders->user, to + 4, word(orders));
			if (first >> 24 & 7)
				interrupt(0x14, 181, queue->number);
			break;
		case 0x79:	/* Registers. */
			first = 0xc000 + (word(orders) & 0xffff);
			for (i = 1; i < count_of; i++)
				registers[first++] = word(orders);
			break;
		case 0xa2:
			first = word(orders);
			value = word(orders) >> 2 & 0x3ffffff;
			to = address(orders);
			open_queue(first, value, to, address(orders));
			break;
		case 0xa3: {
			struct queue *closed;
			first = word(orders);
			value = word(orders) >> 2 & 0x3ffffff;
			closed = find_queue(value);
			if (closed != NULL && (first & 3) != 3)
				close_queue(closed);
			to = address(orders);
			if (to != 0)
				put(0, to, word(orders));
			break;
		}
		case 0xa4:
			(void)word(orders);
			(void)word(orders);
			to = address(orders);
			put(0, to, word(orders));
			break;
		}
		orders->next = after;
	}
	return true;
}

/* Those of the part that copies. */
static bool
move(struct queue *queue, struct orders *orders)
{
	while (orders->next < orders->end) {
		u64 start = orders->next, to, from, mask;
		u32 header = word(orders), value, size;

		count.packets++;
		switch (header & 255) {
		case 0:
			orders->next += header >> 16 & 0x3fff;
			break;
		case 1:
			if ((header >> 8 & 255) != 0)
				goto unknown;
			size = (word(orders) & 0x3fffffff) + 1;
			(void)word(orders);
			from = address(orders);
			to = address(orders);
			copy(orders->user, to, from, size, NULL);
			break;
		case 2:
			to = address(orders);
			for (size = (word(orders) & 0xfffff) + 1; size > 0; size--, to += 4)
				put(orders->user, to, word(orders));
			break;
		case 4: {
			struct orders more = { .user = header >> 16 & 15 };
			more.at = address(orders);
			more.words = more.end = word(orders) & 0xfffff;
			(void)address(orders);
			if (more.words != 0)
				(void)move(queue, &more);
			break;
		}
		case 5:
			to = address(orders);
			put(orders->user, to, word(orders));
			break;
		case 6:
			(void)word(orders);
			interrupt(8, 224, 0);
			break;
		case 8:
			if ((header >> 8 & 255) == 4) {
				orders->next += 3;
				break;
			}
			to = address(orders);
			value = word(orders);
			size = word(orders);
			(void)word(orders);
			if (header >> 31 && !reached(look(orders->user, to), header >> 28 & 7, value, size)) {
				orders->next = start;
				return false;
			}
			break;
		case 9:
			to = address(orders);
			value = word(orders);
			size = word(orders);
			if (look(orders->user, to) != value)
				orders->next += size & 0x3fff;
			break;
		case 11:
			to = address(orders);
			value = word(orders);
			size = (word(orders) & 0x3fffffff) + 1;
			copy(orders->user, to, 0, size, &value);
			break;
		case 12:	/* A table of pages. */
			to = address(orders);
			mask = address(orders);
			from = address(orders);
			value = word(orders);
			(void)word(orders);
			for (size = (word(orders) & 0x7ffff) + 1; size > 0; size--, to += 8, from += value) {
				put(orders->user, to, from | mask);
				put(orders->user, to + 4, (from | mask) >> 32);
			}
			break;
		case 14:
			value = word(orders) & 0x3ffff;
			registers[value & 0x1ffff] = word(orders);
			break;
		case 17:
			orders->next += 4;
			break;
		default:
unknown:
			lost("order to copy", orders->user, header);
			return true;
		}
	}
	return true;
}

static void
answer_queues(void)
{
	int i;

	open_first_queues();
	for (i = 0; i < nitems(queues); i++) {
		struct queue *queue = &queues[i];
		u64 written = queue->kind ? *(volatile u64 *)&bells[queue->bell] : 0;
		struct orders orders = { 0, queue->orders, queue->words, queue->done };

		if (queue->kind == COPIES)
			written /= 4;
		if (queue->kind == 0 || written <= queue->done)
			continue;
		orders.end = written;
		if (queue->kind == COPIES)
			(void)move(queue, &orders);
		else
			(void)draw(queue, &orders);
		if (queue->kind == 0 || orders.next == queue->done)
			continue;
		queue->done = min(orders.next, written);
		wmb();
		if (queue->kind == COPIES)
			put(0, queue->report + 4, queue->done * 4 >> 32);
		put(0, queue->report, queue->kind == COPIES ? queue->done * 4 : queue->done);
	}
}

/* Who asks for a translation to be forgotten is told at once that it is, for each of the lists. Before it,
   some take a turn: it is always free. */
static void
answer_lists(void)
{
	int i;

	for (i = 0; i < 18; i++) {
		registers[REG(GC, 0, 0x160d) + i] = 1;
		registers[REG(GC, 0, 0x1631) + i] = ~0;
		registers[REG(MMHUB, 1, 0xa00) + i * 8] = 1;
		registers[REG(MMHUB, 1, 0xa02) + i * 8] = ~0;
	}
}

/* ---- Its video ---- */

/* Each one has its registers, and in them its place, its size, and how far it is written and read. */
static const struct video {
	u32 low, high, size, written, read, bell, source;
} videos[] = {
	{ VIDEO(0x432), VIDEO(0x433), VIDEO(0x2de), VIDEO(0x2e1), VIDEO(0x2e0), 0x310, 124 },
	{ VIDEO(0xaa), VIDEO(0xab), VIDEO(0xac), VIDEO(0xae), VIDEO(0xad), 0x312, 119 },
	{ VIDEO(0xaf), VIDEO(0xb0), VIDEO(0xb1), VIDEO(0xb3), VIDEO(0xb2), 0x313, 120 },
	{ PHOTO(0x166), PHOTO(0x167), PHOTO(0x113), PHOTO(0x100), PHOTO(0x10a), 0x311, 153 },
};

/* The part that decodes: values for its own registers, and one of those gives the order. */
static void
decode(struct orders *orders)
{
	static u32 first, second, context, user, low, high;

	while (orders->next < orders->end) {
		u32 header = word(orders), value;

		if (header >> 30 != 0)
			continue;
		count.packets++;
		value = word(orders);
		switch (header & 0xffff) {
		case 0x10:
			first = value;
			break;
		case 0x11:
			second = value;
			break;
		case 0x27:
			context = value;
			break;
		case 0x431:
			user = value;
			break;
		case 0x3b4:
			low = value;
			break;
		case 0x3b5:
			high = value;
			break;
		case 0x25c:	/* The video itself. It only has to be there. */
			(void)look(user, (u64)high << 32 | low);
			break;
		case 0xc01d:
			registers[VIDEO(0x1d)] = value;
			break;
		case 0x0f:
			if (!(value >> 31))
				break;
			if ((value >> 1 & 63) == 0)
				put(0, (u64)second << 32 | first, context);
			else if ((value >> 1 & 63) == 1)
				interrupt(0x10, 124, 0);
			else if ((value >> 1 & 63) == 4)
				registers[first >> 2 & 0x1ffff] = second;
			break;
		}
	}
}

/* The part that encodes. */
static void
encode(struct orders *orders, u32 source)
{
	while (orders->next < orders->end) {
		u32 value, user;
		u64 to;

		count.packets++;
		switch (word(orders)) {
		case 0:
		case 1:
			break;
		case 2:
			user = word(orders);
			to = address(orders);
			(void)word(orders);
			(void)look(user, to);
			break;
		case 3:
			to = address(orders);
			put(0, to, word(orders));
			break;
		case 4:
			interrupt(0x10, source, 0);
			break;
		case 11:
			value = word(orders) >> 2 & 0x1ffff;
			registers[value] = word(orders);
			break;
		case 12:
			orders->next += 3;
			break;
		default:
			lost("order to encode", orders->user, orders->next);
			return;
		}
	}
}

/* The part of the photos. */
static void
develop(struct orders *orders)
{
	static u32 data, low, high, user, more_low, more_high, outside;

	while (orders->next < orders->end) {
		u32 header = word(orders), value = word(orders);

		count.packets++;
		if (header >> 28 == 7)
			interrupt(0x10, 153, 0);
		if (header >> 28 != 0)
			continue;
		switch (header & 0x3ffff) {
		case 0x401f:
			registers[PHOTO(0x9f)] = value;
			break;
		case 0x402a:
			data = value;
			break;
		case 0x40ea:
			low = value;
			break;
		case 0x40eb:
			high = value;
			break;
		case 0x4029:
			if (value == 8)
				put(0, (u64)high << 32 | low, data);
			break;
		case 0x40cf:
			user = value & 15;
			break;
		case 0x40e8:
			more_low = value;
			break;
		case 0x40e9:
			more_high = value;
			break;
		case 0x4082: {
			struct orders more = { user, (u64)more_high << 32 | more_low, value, 0, value };
			/* One does not call another. */
			if (value != 0 && orders->at != more.at)
				develop(&more);
			break;
		}
		case 0x1bfff:
			outside = value;
			break;
		case 0x18000:
			/* This one is a register of its own, for the interrupt. */
			if (outside != 0x3fbc)
				registers[outside >> 2 & 0x1ffff] = value;
			break;
		}
	}
}

static void
answer_video(void)
{
	static u32 done;
	u32 power = registers[VIDEO(0)], state = 0;
	int i;

	/* Each piece is on or off as asked: 1 and 2 to ask, 0 and 2 to answer. */
	for (i = 0; i < 32; i += 2)
		state |= (power >> i & 3) == 2 ? 2U << i : 0;
	registers[VIDEO(1)] = state;
	registers[VIDEO(0x80)] |= 2;
	registers[PHOTO(0x109)] |= 1;
	/* It turns itself on and off, unless it is asked to pause that. */
	state = registers[VIDEO(0x14)] & 4;
	if (state)
		registers[VIDEO(0x14)] |= 8;
	registers[VIDEO(4)] = (registers[VIDEO(4)] & ~3U) | (state ? 2 : 1);
	/* When it goes on after a pause, it remembers what it had already read. */
	if (registers[videos[0].read] == 0 && registers[videos[0].written] == done)
		registers[videos[0].read] = done;

	for (i = 0; i < nitems(videos); i++) {
		const struct video *video = &videos[i];
		struct orders orders = {};
		u32 rung;

		orders.at = (u64)registers[video->high] << 32 | registers[video->low];
		orders.words = i == 0 ? 1U << (registers[video->size] & 31) >> 2 : registers[video->size];
		if (orders.at == 0 || orders.words == 0)
			continue;
		rung = atomic_swap_uint(&bells[video->bell], ~0U);
		if (rung != ~0U)
			registers[video->written] = rung;
		orders.next = registers[video->read];
		orders.end = registers[video->written];
		if (orders.next == orders.end)
			continue;
		if (orders.end < orders.next)
			orders.end += orders.words;
		if (i == 0)
			decode(&orders);
		else if (i == 3)
			develop(&orders);
		else
			encode(&orders, video->source);
		wmb();
		registers[video->read] = registers[video->written];
		if (i == 0)
			done = registers[video->read];
	}
}

/* The processor of the screens says that it is ready, and that it has done all that it is told. */
static void
answer_screen(void)
{
	bool on = registers[SCREEN(0x1f6)] & 1 << 16 && !(registers[SCREEN(0x200)] & 1);

	registers[SCREEN(0x1e3)] = on ? 7 : 0;
	if (on)
		registers[SCREEN(0x1d7)] = registers[SCREEN(0x1d6)];
	registers[SCREEN(0x1f8)] &= ~(1U << 31);
}

static void
answer(void)
{
	static unsigned int busy;
	/* Whoever waits may not let others run: this one cannot be left halfway. */
	u_long state = intr_disable();

	if (atomic_swap_uint(&busy, 1)) {
		intr_restore(state);
		return;
	}
	answer_psp();
	answer_smu();
	answer_lists();
	answer_queues();
	answer_video();
	answer_screen();
	atomic_swap_uint(&busy, 0);
	intr_restore(state);
}

/* ---- What it says of itself ---- */

struct block {
	int id, major, minor, revision;
	const struct IP_BASE *base;
};

static u16
sum(const u8 *data, int size)
{
	u16 total = 0;

	while (size-- > 0)
		total += *data++;
	return total;
}

static void
write_blocks(u8 *binary)
{
	static const struct block blocks[] = {
		{ GC_HWID, 10, 3, 3, &GC_BASE }, { HDP_HWID, 5, 2, 0, &HDP_BASE },
		{ SDMA0_HWID, 5, 2, 3, &SDMA0_BASE }, { MMHUB_HWID, 2, 4, 1, &MMHUB_BASE },
		{ ATHUB_HWID, 2, 4, 1, &ATHUB_BASE }, { NBIF_HWID, 7, 5, 0, &NBIO_BASE },
		{ MP0_HWID, 13, 0, 3, &MP0_BASE }, { MP1_HWID, 13, 0, 3, &MP1_BASE },
		{ UVD_HWID, 3, 1, 1, &VCN_BASE }, { DF_HWID, 4, 1, 2, &DF_BASE },
		{ DMU_HWID, 3, 1, 3, &DCN_BASE }, { OSSSYS_HWID, 5, 2, 1, &OSSSYS_BASE },
		{ SMUIO_HWID, 13, 0, 10, &SMUIO_BASE }, { THM_HWID, 13, 0, 3, &THM_BASE },
		{ CLKA_HWID, 13, 0, 3, &CLK_BASE }, { UMC_HWID, 8, 7, 3, &UMC_BASE },
	};
	struct binary_header *header = (void *)binary;
	struct ip_discovery_header *list = (void *)(binary + sizeof(*header));
	struct die_header *die = (void *)(list + 1);
	struct ip_v3 *ip = (void *)(die + 1);
	struct gc_info_v1_0 *shape;
	int i, j;

	memset(binary, 0, 10 << 10);
	list->signature = DISCOVERY_TABLE_SIGNATURE;
	list->version = 3;
	list->num_dies = 1;
	list->die_info[0].die_offset = (u8 *)die - binary;
	die->num_ips = nitems(blocks);
	for (i = 0; i < nitems(blocks); i++) {
		ip->hw_id = blocks[i].id;
		ip->major = blocks[i].major;
		ip->minor = blocks[i].minor;
		ip->revision = blocks[i].revision;
		ip->num_base_address = 6;
		for (j = 0; j < 6; j++)
			ip->base_address[j] = blocks[i].base->instance[0].segment[j];
		ip = (void *)&ip->base_address[6];
	}
	list->size = (u8 *)ip - (u8 *)list;
	header->table_list[IP_DISCOVERY].offset = (u8 *)list - binary;
	header->table_list[IP_DISCOVERY].checksum = sum((u8 *)list, list->size);

	/* That of a Radeon 680M. */
	shape = (void *)ip;
	shape->header.table_id = GC_TABLE_ID;
	shape->header.version_major = 1;
	shape->header.size = sizeof(*shape);
	shape->gc_num_se = 1;
	shape->gc_num_sa_per_se = 2;
	shape->gc_num_wgp0_per_sa = 3;
	shape->gc_num_rb_per_se = 4;
	shape->gc_num_gl2c = 4;
	shape->gc_num_gprs = 1024;
	shape->gc_num_max_gs_thds = 32;
	shape->gc_gs_table_depth = 32;
	shape->gc_gsprim_buff_depth = 1792;
	shape->gc_parameter_cache_depth = 512;
	shape->gc_double_offchip_lds_buffer = 1;
	shape->gc_wave_size = 32;
	shape->gc_max_waves_per_simd = 16;
	shape->gc_max_scratch_slots_per_cu = 32;
	shape->gc_lds_size = 64;
	shape->gc_num_sc_per_se = 1;
	shape->gc_num_packer_per_sc = 4;
	header->table_list[GC].offset = (u8 *)shape - binary;
	header->table_list[GC].checksum = sum((u8 *)shape, sizeof(*shape));

	header->binary_signature = BINARY_SIGNATURE;
	header->binary_size = (u8 *)(shape + 1) - binary;
	i = offsetof(struct binary_header, binary_checksum) + sizeof(header->binary_checksum);
	header->binary_checksum = sum(binary + i, header->binary_size - i);
}

/* A table of ACPI with a BIOS that says as little as possible. */
const void *
chip_bios(int bus, int device, int function)
{
	enum { TABLE_SIZE = 76, IMAGE = TABLE_SIZE + 28, ROM = 0x100, DATA = 0x140, FIRMWARE = 0x200,
	    SYSTEM = 0x280, SIZE = 0x1000 };
	static u8 table[IMAGE + SIZE] __aligned(8);
	u8 *bios = table + IMAGE;
	struct atom_master_data_table_v2_1 *data = (void *)(bios + DATA);
	struct atom_firmware_info_v3_2 *firmware = (void *)(bios + FIRMWARE);
	struct atom_integrated_system_info_v2_2 *system = (void *)(bios + SYSTEM);
	u32 *place = (void *)(table + TABLE_SIZE);

	memset(table, 0, sizeof(table));
	memcpy(table, "VFCT", 4);
	*(u32 *)(table + 4) = sizeof(table);
	*(u32 *)(table + 52) = TABLE_SIZE;
	place[0] = bus;
	place[1] = device;
	place[2] = function;
	place[3] = 0x16811002;
	place[6] = SIZE;

	*(u16 *)bios = 0xaa55;
	memcpy(bios + 0x30, " 761295520", 10);
	*(u16 *)(bios + 0x48) = ROM;
	strlcpy(bios + 0x60, "ATOMBIOSBK-AMD VER020.003.000.000.000000", 0x40);
	memcpy(bios + ROM + 4, "ATOM", 4);
	*(u16 *)(bios + ROM + 0x1e) = DATA + 0x80;
	*(u16 *)(bios + ROM + 0x20) = DATA;
	data->listOfdatatables.firmwareinfo = FIRMWARE;
	data->listOfdatatables.integratedsysteminfo = SYSTEM;
	firmware->table_header.structuresize = sizeof(*firmware);
	firmware->table_header.format_revision = 3;
	firmware->table_header.content_revision = 2;
	firmware->bios_scratch_reg_startaddr = REG(DCN, 2, 0x3b);
	firmware->bootup_sclk_in10khz = 40000;
	firmware->bootup_mclk_in10khz = 160000;
	system->table_header.structuresize = sizeof(*system);
	system->table_header.format_revision = 2;
	system->table_header.content_revision = 2;
	system->memorytype = LpDdr5MemType;
	system->umachannelnumber = 4;
	return table;
}

unsigned int
chip_place(const void *table)
{
	const u32 *place = table + *(u32 *)(table + 52);

	return place[0] << 16 | place[1] << 11 | place[2] << 8;
}

/* Where a BIOS leaves its notes. */
static u32
scratch_of(const u8 *table)
{
	const u8 *bios = table + *(u32 *)(table + 52) + 28;
	const u8 *header = bios + *(u16 *)(bios + 0x48);
	const struct atom_master_data_table_v2_1 *data = (void *)(bios + *(u16 *)(header + 0x20));
	const struct atom_firmware_info_v3_1 *firmware =
	    (void *)(bios + data->listOfdatatables.firmwareinfo);

	return firmware->bios_scratch_reg_startaddr;
}

/* ---- */

static void (*listener)(void *);
static void *listener_argument;

void
chip_listen(void (*function)(void *), void *argument)
{
	listener_argument = argument;
	listener = function;
}

/* It works by itself too, and only from here it interrupts: whoever waits may have what the interrupt needs. */
static void
work(void *unused)
{
	static int never;

	for (;;) {
		tsleep_nsec(&never, PWAIT, "chip", MSEC_TO_NSEC(1));
		answer();
		if (pending && listener != NULL) {
			u_long state = intr_disable();
			pending = false;
			listener(listener_argument);
			intr_restore(state);
		}
	}
}

void
chip_start(unsigned long long at, unsigned long long size, unsigned long long registers_at,
    unsigned long long bells_at)
{
	direct = (char *)host->direct;
	memory_at = at;
	memory_size = size;
	memory = direct + at;
	registers = (volatile u32 *)(direct + registers_at);
	bells = (volatile u32 *)(direct + bells_at);

	write_blocks(memory + size - (64 << 10));
	registers[PSP(33)] = 0x80000000;
	/* In MiB. */
	registers[REG(NBIO, 2, 0xc3)] = size >> 20;
	registers[FB_OFFSET] = at >> 24;
	registers[FB_BASE] = SEEN_AT >> 24;
	registers[FB_TOP] = (SEEN_AT + size - 1) >> 24;
	registers[PSP(64)] = PSP_READY;
	/* It is alive. */
	registers[PSP(81)] = 1;
	registers[SMU(90)] = 1;
	/* Its BIOS has already started it. */
	registers[scratch_of(host->vfct) + 7] = 0x200;
	/* The SMU attends to its messages. */
	*find_far(0x3b10024) = 1;
	answer_lists();
	/* The firmware of the part that draws has been loaded. */
	registers[REG(GC, 1, 0x4e8d)] = 0x80000000;
	/* It has a processor for the screens, and its clock is on. */
	registers[SCREEN(0xca)] = 1 << 16;
	registers[SCREEN(0x524)] = 1 << 12;
	port_waiting = answer;
	kthread_create(work, NULL, NULL, "chip");
}

void
chip_describe(void)
{
	printf("chip: %u orders for the PSP, %u for the SMU, %u in queues with %u copies, %u interrupts, "
	    "%u lost\n", count.commands, count.messages, count.packets, count.copies, count.interrupts,
	    count.lost);
}
