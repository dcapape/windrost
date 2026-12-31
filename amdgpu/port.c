/*
 * What the graphics drivers of OpenBSD ask of their kernel, on top of that of windrost.
 *
 * Here are only memory, threads, time and PCI. Tasks, locks with waiting, DMA and text are files of
 * OpenBSD itself (see build.py).
 */
#include <sys/param.h>
#include <sys/systm.h>
#include <sys/kernel.h>
#include <sys/proc.h>
#include <sys/sched.h>
#include <sys/malloc.h>
#include <sys/mutex.h>
#include <sys/pool.h>
#include <sys/timeout.h>
#include <sys/kthread.h>
#include <sys/task.h>
#include <sys/extent.h>
#include <sys/event.h>
#include <sys/selinfo.h>
#include <sys/device.h>
#include <uvm/uvm_extern.h>
#include <machine/bus.h>
#include <machine/cpufunc.h>
#include <dev/pci/pcireg.h>
#include <dev/pci/pcivar.h>

#include "host.h"
#include "program.h"

void taskq_init(void);
void x86_bus_space_init(void);

const struct host *host;

/* ---- Processors, interrupts and locks ---- */

struct cpu_info port_processors[64];
/* Whether interrupts were enabled before the first lock of each one. */
static int were_enabled[64];
int cold = 1;
int ncpus = 1;
int ncpusfound = 1;
int db_active = 0;
char cpu_vendor[16];
int cpu_ecxfeature;

struct cpu_info *
port_curcpu(void)
{
	return &port_processors[host->processor() % nitems(port_processors)];
}

/* In the drivers, what is excluded by levels is excluded by locks too. */
int splraise(int level) { return 0; }
int spllower(int level) { return 0; }

void
__mtx_init(struct mutex *mtx, int ipl)
{
	mtx->mtx_owner = 0;
	mtx->mtx_wantipl = ipl;
	mtx->mtx_oldipl = 0;
}

/*
 * With interrupts disabled until the last one is released, whatever the order. The first one keeps
 * in the processor whether they were enabled.
 */
static int
take(struct mutex *mtx, int wait)
{
	u_long flags = intr_disable();
	struct cpu_info *ci = curcpu();

	while (atomic_cas_ulong(&mtx->mtx_owner, 0, (u_long)ci) != 0) {
		if (mtx->mtx_owner == (u_long)ci)
			panic("mtx %p: locking against myself", mtx);
		if (!wait) {
			intr_restore(flags);
			return 0;
		}
		while (mtx->mtx_owner != 0) {
			host->serve();
			CPU_BUSY_CYCLE();
		}
	}
	membar_enter_after_atomic();
	if (ci->ci_mutex_level++ == 0)
		were_enabled[ci->ci_cpuid] = (flags & PSL_I) != 0;
	return 1;
}

void mtx_enter(struct mutex *mtx) { take(mtx, 1); }
int mtx_enter_try(struct mutex *mtx) { return take(mtx, 0); }

void
mtx_leave(struct mutex *mtx)
{
	struct cpu_info *ci = curcpu();
	int enable;

	MUTEX_ASSERT_LOCKED(mtx);
	enable = --ci->ci_mutex_level == 0 && were_enabled[ci->ci_cpuid];
	membar_exit();
	mtx->mtx_owner = 0;
	if (enable)
		intr_enable();
}

/* The big lock. Nothing that runs here needs it: each part has its own. */
void _kernel_lock(void) {}
void _kernel_unlock(void) {}
int _kernel_lock_held(void) { return 1; }

/* ---- Threads ---- */

struct thread {
	struct proc proc;
	struct process process;
	uint64_t id;
	volatile int asleep;
	void (*function)(void *);
	void *argument;
	/* How many times it has asked for the SSE registers, and what there was in them. */
	int floats;
	void *before;
};

/* In the interrupts of threads that are not of the driver, and in those that only pass by. */
static struct thread nobody;
static struct thread threads[256];
static struct mutex threads_lock = MUTEX_INITIALIZER(IPL_HIGH);
struct mutex sched_lock = MUTEX_INITIALIZER(IPL_HIGH);

#define THREAD(p) ((struct thread *)(p))

static struct thread *
find_thread(uint64_t id)
{
	u_int i, at = id % nitems(threads);

	/* Those that leave put `1`, so as not to cut the search. */
	for (i = 0; i < nitems(threads); i++) {
		struct thread *t = &threads[(at + i) % nitems(threads)];
		if (t->id == id)
			return t;
		if (t->id == 0)
			break;
	}
	return NULL;
}

struct proc *
port_curproc(void)
{
	struct thread *t = find_thread(host->thread() + 2);
	return t ? &t->proc : &nobody.proc;
}

static void
set_up_thread(struct thread *t, const char *name)
{
	t->proc.p_p = &t->process;
	t->proc.p_stat = SONPROC;
	t->proc.p_tid = t->id;
	t->process.ps_pid = t->id;
	t->process.ps_mainproc = &t->proc;
	strlcpy(t->process.ps_comm, name, sizeof(t->process.ps_comm));
	strlcpy(t->proc.p_name, name, sizeof(t->proc.p_name));
}

/* The current thread is going to use the driver. Zero if there are already too many. */
int
port_enter(const char *name)
{
	uint64_t id = host->thread() + 2;
	u_int i, at = id % nitems(threads);

	mtx_enter(&threads_lock);
	for (i = 0; i < nitems(threads); i++) {
		struct thread *t = &threads[(at + i) % nitems(threads)];
		if (t->id > 1)
			continue;
		memset(t, 0, sizeof(*t));
		t->id = id;
		set_up_thread(t, name);
		mtx_leave(&threads_lock);
		return 1;
	}
	mtx_leave(&threads_lock);
	return 0;
}

void
port_leave(void)
{
	struct proc *p = curproc;

	KASSERT(p != &nobody.proc && p->p_wchan == NULL);
	mtx_enter(&threads_lock);
	THREAD(p)->id = 1;
	mtx_leave(&threads_lock);
}

/* The code of the screens uses them for its sums. */
void
fpu_kernel_enter(void)
{
	struct thread *t = THREAD(curproc);

	KASSERT(t != &nobody);
	if (t->floats++ == 0)
		t->before = host->start_float();
}

void
fpu_kernel_exit(void)
{
	struct thread *t = THREAD(curproc);

	KASSERT(t->floats > 0);
	if (--t->floats == 0)
		host->end_float(t->before);
}

void dc_fpu_begin(const char *function, const int line) { fpu_kernel_enter(); }
void dc_fpu_end(const char *function, const int line) { fpu_kernel_exit(); }
void dc_assert_fp_enabled(void) { KASSERT(THREAD(curproc)->floats > 0); }

struct birth {
	void (*function)(void *);
	void *argument;
	struct proc *proc;
	char name[MAXCOMLEN + 1];
	volatile int asleep;
};

static void
thread_start(void *argument)
{
	struct birth *birth = argument;
	void (*function)(void *) = birth->function;
	void *data = birth->argument;

	if (!port_enter(birth->name))
		panic("too many threads: %s", birth->name);
	birth->proc = curproc;
	/* From here on, whoever has created it frees it. */
	birth->asleep = 0;
	host->wake(&birth->asleep);
	function(data);
	kthread_exit(0);
}

int
kthread_create(void (*function)(void *), void *argument, struct proc **proc, const char *name)
{
	struct birth birth = { .function = function, .argument = argument, .asleep = 1 };

	strlcpy(birth.name, name, sizeof(birth.name));
	if (!host->spawn(thread_start, &birth))
		return ENOMEM;
	host->sleep(&birth.asleep, HOST_FOREVER);
	if (proc != NULL)
		*proc = birth.proc;
	return 0;
}

void
kthread_create_deferred(void (*function)(void *), void *argument)
{
	function(argument);
}

void
kthread_exit(int code)
{
	port_leave();
	host->exit();
}

void
yield(void)
{
	host->yield();
}

/* ---- Waiting ---- */

void
sleep_setup(const volatile void *channel, int priority, const char *message)
{
	struct proc *p = curproc;

	if (p == &nobody.proc)
		panic("%s: a thread that is not of the driver cannot wait", message);
	SCHED_LOCK();
	THREAD(p)->asleep = 1;
	p->p_wmesg = message;
	p->p_wchan = channel;
	p->p_stat = SSLEEP;
	SCHED_UNLOCK();
}

/* With the lock of the scheduler. */
void
unsleep(struct proc *p)
{
	if (p->p_wchan == NULL)
		return;
	p->p_wchan = NULL;
	p->p_wmesg = NULL;
	p->p_stat = SONPROC;
	THREAD(p)->asleep = 0;
}

int
wakeup_proc(struct proc *p)
{
	int awakened = p->p_wchan != NULL;

	SCHED_ASSERT_LOCKED();
	if (awakened) {
		unsleep(p);
		host->wake(&THREAD(p)->asleep);
	}
	return awakened;
}

int
sleep_finish(uint64_t nsecs, int do_sleep)
{
	struct proc *p = curproc;
	int late;

	if (do_sleep) {
		uint64_t until = HOST_FOREVER;
		if (nsecs != INFSLP)
			until = (host->uptime() + nsecs + 999999) / 1000000;
		host->sleep(&THREAD(p)->asleep, until);
	}
	SCHED_LOCK();
	late = p->p_wchan != NULL;
	unsleep(p);
	SCHED_UNLOCK();
	return late && do_sleep ? EWOULDBLOCK : 0;
}

int
tsleep_nsec(const volatile void *channel, int priority, const char *message, uint64_t nsecs)
{
	sleep_setup(channel, priority, message);
	return sleep_finish(nsecs, 1);
}

int
msleep_nsec(const volatile void *channel, struct mutex *mtx, int priority, const char *message,
    uint64_t nsecs)
{
	int error;

	sleep_setup(channel, priority, message);
	mtx_leave(mtx);
	error = sleep_finish(nsecs, 1);
	if ((priority & PNORELOCK) == 0)
		mtx_enter(mtx);
	return error;
}

static uint64_t
ticks_to_nsecs(int count)
{
	return count == 0 ? INFSLP : (uint64_t)count * tick_nsec;
}

int
tsleep(const volatile void *channel, int priority, const char *message, int count)
{
	return tsleep_nsec(channel, priority, message, ticks_to_nsecs(count));
}

int
msleep(const volatile void *channel, struct mutex *mtx, int priority, const char *message, int count)
{
	return msleep_nsec(channel, mtx, priority, message, ticks_to_nsecs(count));
}

void
wakeup_n(const volatile void *channel, int count)
{
	u_int i;

	SCHED_LOCK();
	for (i = 0; i < nitems(threads) && count != 0; i++) {
		struct thread *t = &threads[i];
		if (t->id > 1 && t->proc.p_wchan == channel) {
			wakeup_proc(&t->proc);
			count--;
		}
	}
	SCHED_UNLOCK();
}

void
wakeup(const volatile void *channel)
{
	wakeup_n(channel, -1);
}

void
assertwaitok(void)
{
	if (curcpu()->ci_mutex_level != 0)
		panic("waiting with a lock held");
}

/* ---- Time ---- */

int hz = 100;
int tick = 10000;
int tick_nsec = 10000000;
int ticks;
volatile unsigned long jiffies;

/* In order. The next one is in `to_process`, which nobody else uses. */
static struct timeout *timeouts;
static struct timeout *running;
static struct mutex timeouts_lock = MUTEX_INITIALIZER(IPL_HIGH);
#define NEXT(to) (*(struct timeout **)&(to)->to_process)

static void
get_time(uint64_t nsecs, struct timespec *ts)
{
	ts->tv_sec = nsecs / 1000000000;
	ts->tv_nsec = nsecs % 1000000000;
}

void nanouptime(struct timespec *ts) { get_time(host->uptime(), ts); }
void getnanouptime(struct timespec *ts) { get_time(host->uptime(), ts); }
void nanotime(struct timespec *ts) { get_time(host->date(), ts); }
void getnanotime(struct timespec *ts) { get_time(host->date(), ts); }
time_t gettime(void) { return host->date() / 1000000000; }
time_t getuptime(void) { return host->uptime() / 1000000000; }
uint64_t getnsecuptime(void) { return host->uptime(); }
uint64_t nsecuptime(void) { return host->uptime(); }

void
microuptime(struct timeval *tv)
{
	uint64_t now = host->uptime();
	tv->tv_sec = now / 1000000000;
	tv->tv_usec = now % 1000000000 / 1000;
}

/* The pretend chip of the check, which works meanwhile. */
void (*port_waiting)(void);

static void
wait_exactly(int usecs)
{
	uint64_t end = host->uptime() + (uint64_t)usecs * 1000;
	if (port_waiting != NULL)
		port_waiting();
	while (host->uptime() < end)
		CPU_BUSY_CYCLE();
	/* A port with nothing behind. The driver may wait for seconds this way, and VirtualBox sometimes stops
	   attending its clocks while nothing leaves the machine: this makes it rarer. */
	if (usecs >= 1000)
		(void)inb(0x80);
}
void (*delay_func)(int) = wait_exactly;

void
port_tick(void)
{
	int due;

	ticks++;
	jiffies++;
	mtx_enter(&timeouts_lock);
	due = timeouts != NULL && timeouts->to_time - ticks <= 0;
	mtx_leave(&timeouts_lock);
	if (due)
		wakeup(&timeouts);
}

static void
timeout_thread(void *unused)
{
	mtx_enter(&timeouts_lock);
	for (;;) {
		struct timeout *to = timeouts;
		void (*function)(void *);
		void *argument;

		if (to == NULL || to->to_time - ticks > 0) {
			msleep_nsec(&timeouts, &timeouts_lock, PWAIT, "timeouts", INFSLP);
			continue;
		}
		timeouts = NEXT(to);
		to->to_flags &= ~TIMEOUT_ONQUEUE;
		to->to_flags |= TIMEOUT_TRIGGERED;
		function = to->to_func;
		argument = to->to_arg;
		running = to;
		mtx_leave(&timeouts_lock);
		/* From here on it may no longer exist. */
		function(argument);
		mtx_enter(&timeouts_lock);
		running = NULL;
		wakeup(&running);
	}
}

void
timeout_set_flags(struct timeout *to, void (*function)(void *), void *argument, int clock, int flags)
{
	memset(to, 0, sizeof(*to));
	to->to_func = function;
	to->to_arg = argument;
	to->to_kclock = clock;
	to->to_flags = flags | TIMEOUT_INITIALIZED;
}

void
timeout_set(struct timeout *to, void (*function)(void *), void *argument)
{
	timeout_set_flags(to, function, argument, KCLOCK_NONE, 0);
}

void
timeout_set_proc(struct timeout *to, void (*function)(void *), void *argument)
{
	timeout_set_flags(to, function, argument, KCLOCK_NONE, TIMEOUT_PROC);
}

/* With their lock. */
static int
forget(struct timeout *to)
{
	struct timeout **at;

	if (!timeout_pending(to))
		return 0;
	for (at = &timeouts; *at != to; at = &NEXT(*at))
		KASSERT(*at != NULL);
	*at = NEXT(to);
	to->to_flags &= ~TIMEOUT_ONQUEUE;
	return 1;
}

int
timeout_add(struct timeout *to, int count)
{
	struct timeout **at;
	int is_new;

	KASSERT(timeout_initialized(to) && count >= 0);
	mtx_enter(&timeouts_lock);
	is_new = !forget(to);
	to->to_time = ticks + count;
	to->to_flags &= ~TIMEOUT_TRIGGERED;
	for (at = &timeouts; *at != NULL && (*at)->to_time - to->to_time <= 0;)
		at = &NEXT(*at);
	NEXT(to) = *at;
	*at = to;
	to->to_flags |= TIMEOUT_ONQUEUE;
	mtx_leave(&timeouts_lock);
	return is_new;
}

int
timeout_add_nsec(struct timeout *to, uint64_t nsecs)
{
	return timeout_add(to, MIN(nsecs / tick_nsec, INT_MAX - 1) + 1);
}
int timeout_add_msec(struct timeout *to, uint64_t n) { return timeout_add_nsec(to, n * 1000000); }
int timeout_add_usec(struct timeout *to, uint64_t n) { return timeout_add_nsec(to, n * 1000); }
int timeout_add_sec(struct timeout *to, int n) { return timeout_add(to, n * hz); }

int
timeout_abs_ts(struct timeout *to, const struct timespec *when)
{
	uint64_t at = when->tv_sec * 1000000000ULL + when->tv_nsec, now = host->uptime();
	return timeout_add_nsec(to, at > now ? at - now : 0);
}

int
timeout_del(struct timeout *to)
{
	int was;

	mtx_enter(&timeouts_lock);
	was = forget(to);
	to->to_flags &= ~TIMEOUT_TRIGGERED;
	mtx_leave(&timeouts_lock);
	return was;
}

void
timeout_barrier(struct timeout *to)
{
	mtx_enter(&timeouts_lock);
	while (running == to)
		msleep_nsec(&running, &timeouts_lock, PWAIT, "timeout", INFSLP);
	mtx_leave(&timeouts_lock);
}

int
timeout_del_barrier(struct timeout *to)
{
	int was = timeout_del(to);
	timeout_barrier(to);
	return was;
}

/* ---- Pages ---- */

/*
 * Each page of the computer has a `vm_page`, all of them in a row by number. Those addresses are only
 * reserved: they get memory when one of theirs is allocated.
 */
static struct vm_page *pages;
static uint8_t *backed;
static struct mutex pages_lock = MUTEX_INITIALIZER(IPL_HIGH);
#define PER_PAGE(number) ((number) * sizeof(struct vm_page) / PAGE_SIZE)

struct uvmexp uvmexp;
int physmem;
struct uvm_constraint_range dma_constraint = { 0, 0xffffffffUL };
struct uvm_constraint_range no_constraint = { 0, ~0UL };
vaddr_t pmap_direct_base, pmap_direct_end;
struct pmap kernel_pmap_store;
struct vm_map *kernel_map, *phys_map;

const struct kmem_pa_mode kp_none = { .kp_nomem = 1 };
const struct kmem_pa_mode kp_zero = { .kp_zero = 1, .kp_constraint = &no_constraint };
const struct kmem_pa_mode kp_dirty = { .kp_constraint = &no_constraint };
const struct kmem_pa_mode kp_dma = { .kp_constraint = &dma_constraint };
const struct kmem_pa_mode kp_dma_zero = { .kp_zero = 1, .kp_constraint = &dma_constraint };
const struct kmem_va_mode kv_any = {};
const struct kmem_va_mode kv_page = {};
const struct kmem_dyn_mode kd_waitok = { .kd_waitok = 1 };
const struct kmem_dyn_mode kd_nowait = {};
const struct kmem_dyn_mode kd_trylock = { .kd_trylock = 1 };

static int
start_pages(void)
{
	u_long count = atop(host->memory_end), size = PER_PAGE(count) + 1;

	pages = (struct vm_page *)host->reserve(size);
	backed = host->allocate(size);
	physmem = uvmexp.npages = count;
	pmap_direct_base = host->direct;
	pmap_direct_end = host->direct + host->memory_end;
	return pages != NULL && backed != NULL;
}

/* Gives memory to the `vm_page` of those pages. */
static int
back_pages(u_long number, u_long count)
{
	u_long at;

	for (at = PER_PAGE(number); at <= PER_PAGE(number + count); at++) {
		uint64_t frame;
		int ok = 1;

		if (backed[at])
			continue;
		frame = host->frames(1, HOST_FOREVER);
		if (frame == HOST_NOTHING)
			return 0;
		mtx_enter(&pages_lock);
		if (!backed[at]) {
			ok = host->map((vaddr_t)pages + ptoa(at), frame, HOST_WRITE);
			backed[at] = ok;
			frame = ok ? HOST_NOTHING : frame;
		}
		mtx_leave(&pages_lock);
		if (frame != HOST_NOTHING)
			host->free_frames(frame, 1);
		if (!ok)
			return 0;
	}
	return 1;
}

struct vm_page *
PHYS_TO_VM_PAGE(paddr_t address)
{
	u_long number = atop(address);

	if (address >= host->memory_end || !backed[PER_PAGE(number)] || !backed[PER_PAGE(number + 1)])
		return NULL;
	/* The one of a page that nobody has allocated here is empty. */
	return pages[number].phys_addr == trunc_page(address) && pages[number].wire_count
	    ? &pages[number] : NULL;
}

static int
add_pages(u_long count, paddr_t high, struct pglist *list)
{
	uint64_t address = host->frames(count, high);
	u_long i;

	if (address == HOST_NOTHING)
		return 0;
	if (!back_pages(atop(address), count)) {
		host->free_frames(address, count);
		return 0;
	}
	for (i = 0; i < count; i++) {
		struct vm_page *page = &pages[atop(address) + i];
		memset(page, 0, sizeof(*page));
		page->phys_addr = address + ptoa(i);
		page->wire_count = 1;
		TAILQ_INSERT_TAIL(list, page, pageq);
	}
	return 1;
}

int
uvm_pglistalloc(psize_t size, paddr_t low, paddr_t high, paddr_t alignment, paddr_t boundary,
    struct pglist *list, int segments, int flags)
{
	u_long count = atop(round_page(size)), i;
	/* `high` is the last address that is good. */
	paddr_t limit = high == ~0UL ? high : high + 1;

	KASSERT(low == 0 && boundary == 0);
	if (alignment > PAGE_SIZE) {
		/* The extra ones on both sides are given back. */
		u_long extra = atop(alignment);
		uint64_t start = host->frames(count + extra, limit), good;
		if (start == HOST_NOTHING)
			return ENOMEM;
		good = roundup(start, alignment);
		if (good > start)
			host->free_frames(start, atop(good - start));
		host->free_frames(good + ptoa(count), extra - atop(good - start));
		if (!back_pages(atop(good), count)) {
			host->free_frames(good, count);
			return ENOMEM;
		}
		for (i = 0; i < count; i++) {
			struct vm_page *page = &pages[atop(good) + i];
			memset(page, 0, sizeof(*page));
			page->phys_addr = good + ptoa(i);
			page->wire_count = 1;
			TAILQ_INSERT_TAIL(list, page, pageq);
		}
		return 0;
	}
	if (add_pages(count, limit, list))
		return 0;
	if (segments < count)
		return ENOMEM;
	for (i = 0; i < count; i++) {
		if (!add_pages(1, limit, list)) {
			uvm_pglistfree(list);
			TAILQ_INIT(list);
			return ENOMEM;
		}
	}
	return 0;
}

void
uvm_pglistfree(struct pglist *list)
{
	struct vm_page *page;

	while ((page = TAILQ_FIRST(list)) != NULL) {
		TAILQ_REMOVE(list, page, pageq);
		KASSERT(page->wire_count != 0);
		page->wire_count = 0;
		host->free_frames(page->phys_addr, 1);
	}
}

psize_t uvm_pagecount(struct uvm_constraint_range *range) { return physmem; }
void uvm_wait(const char *message) { tsleep_nsec(&uvmexp, PWAIT, message, MSEC_TO_NSEC(10)); }

void
uvm_pagecopy(struct vm_page *from, struct vm_page *to)
{
	memcpy((void *)pmap_map_direct(to), (void *)pmap_map_direct(from), PAGE_SIZE);
}

void
pmap_zero_page(struct vm_page *page)
{
	memset((void *)pmap_map_direct(page), 0, PAGE_SIZE);
}

/* ---- Addresses ---- */

int
pmap_enter(pmap_t pmap, vaddr_t va, paddr_t pa, vm_prot_t prot, int flags)
{
	u_int kind = prot & PROT_WRITE ? HOST_WRITE : 0;

	if (pmap != pmap_kernel()) {
		struct program_pmap *program = (struct program_pmap *)pmap;

		if (pa & PMAP_WC)
			kind |= HOST_WRITE_COMBINING;
		else if (pa & PMAP_NOCACHE)
			kind |= HOST_NO_CACHE;
		return host->show(program->view, va, pa & PMAP_PA_MASK, kind) ? 0 : ENOMEM;
	}
	if (pa & PMAP_NOCACHE)
		kind |= HOST_NO_CACHE;
	else if (pa & PMAP_WC)
		kind |= HOST_WRITE_COMBINING;
	return host->map(va, pa & PMAP_PA_MASK, kind) ? 0 : ENOMEM;
}

void
pmap_kenter_pa(vaddr_t va, paddr_t pa, vm_prot_t prot)
{
	if (pmap_enter(pmap_kernel(), va, pa, prot, 0))
		panic("no memory for the page tables");
}

void pmap_page_remove(struct vm_page *page) { host->hide(VM_PAGE_TO_PHYS(page)); }
void pmap_kremove(vaddr_t va, vsize_t size) { host->unmap(va, atop(size)); }

void
pmap_remove(pmap_t pmap, vaddr_t from, vaddr_t to)
{
	KASSERT(pmap == pmap_kernel());
	host->unmap(from, atop(to - from));
}

boolean_t
pmap_extract(pmap_t pmap, vaddr_t va, paddr_t *pa)
{
	uint64_t found = host->translate(va);

	if (found == HOST_NOTHING)
		return FALSE;
	*pa = found;
	return TRUE;
}

void *
km_alloc(size_t size, const struct kmem_va_mode *kv, const struct kmem_pa_mode *kp,
    const struct kmem_dyn_mode *kd)
{
	u_long count = atop(round_page(size)), i;
	vaddr_t va = host->reserve(count);

	if (va == 0 || kp->kp_nomem)
		return (void *)va;
	for (i = 0; i < count; i++) {
		paddr_t limit = kp->kp_constraint == &dma_constraint ? 1UL << 32 : HOST_FOREVER;
		uint64_t frame = host->frames(1, limit);
		if (frame == HOST_NOTHING || !host->map(va + ptoa(i), frame, HOST_WRITE)) {
			if (frame != HOST_NOTHING)
				host->free_frames(frame, 1);
			while (i-- != 0) {
				frame = host->translate(va + ptoa(i));
				host->unmap(va + ptoa(i), 1);
				host->free_frames(frame, 1);
			}
			host->release(va, count);
			return NULL;
		}
	}
	return (void *)va;
}

void
km_free(void *start, size_t size, const struct kmem_va_mode *kv, const struct kmem_pa_mode *kp)
{
	vaddr_t va = (vaddr_t)start;
	u_long count = atop(round_page(size)), i;

	if (count == 0)
		return;
	for (i = 0; !kp->kp_nomem && i < count; i++) {
		uint64_t frame = host->translate(va + ptoa(i));
		host->unmap(va + ptoa(i), 1);
		host->free_frames(frame, 1);
	}
	host->release(va, count);
}

/* ---- Small pieces ---- */

/*
 * Those of a page or more start at a page, as in OpenBSD: their size is in a page before them. In the
 * others it is in the sixteen bytes before, with a mark: their data may also happen to start at a page.
 */
#define HEADER 16
#define SMALL 0x6c6c616d73UL

void *
malloc(size_t size, int type, int flags)
{
	size_t *header;

	if (size >= PAGE_SIZE) {
		header = km_alloc(size + PAGE_SIZE, &kv_any, &kp_zero, &kd_waitok);
		if (header != NULL) {
			*header = size + PAGE_SIZE;
			return (char *)header + PAGE_SIZE;
		}
	} else {
		header = host->allocate(size + HEADER);
		if (header != NULL) {
			header[0] = size + HEADER;
			header[1] = SMALL;
			return (char *)header + HEADER;
		}
	}
	if ((flags & (M_NOWAIT | M_CANFAIL)) == 0)
		panic("malloc: no memory for %zu bytes", size);
	return NULL;
}

void
free(void *piece, int type, size_t unused)
{
	if (piece == NULL)
		return;
	if (((size_t *)piece)[-1] != SMALL) {
		size_t *header = (size_t *)((char *)piece - PAGE_SIZE);

		if (((vaddr_t)piece & PAGE_MASK) != 0)
			panic("free: %p is not a piece (%lx %lx), from %p", piece, ((size_t *)piece)[-2], ((size_t *)piece)[-1], __builtin_return_address(0));
		km_free(header, *header, &kv_any, &kp_zero);
	} else {
		size_t *header = (size_t *)((char *)piece - HEADER);
		host->free(header, *header);
	}
}

void *
mallocarray(size_t count, size_t size, int type, int flags)
{
	if (size != 0 && count > SIZE_MAX / size) {
		if (flags & M_CANFAIL)
			return NULL;
		panic("mallocarray: overflow");
	}
	return malloc(count * size, type, flags);
}

void
pool_init(struct pool *pool, size_t size, u_int align, int ipl, int flags, const char *name,
    struct pool_allocator *allocator)
{
	memset(pool, 0, sizeof(*pool));
	pool->pr_size = size;
	pool->pr_wchan = name;
}

void *
pool_get(struct pool *pool, int flags)
{
	return malloc(pool->pr_size, M_DRM, M_ZERO | (flags & PR_WAITOK ? M_WAITOK : M_NOWAIT));
}

void pool_put(struct pool *pool, void *item) { free(item, M_DRM, 0); }
void pool_destroy(struct pool *pool) {}

/* ---- Text and chance ---- */

int
printf(const char *format, ...)
{
	char text[512];
	va_list arguments;
	int size;

	va_start(arguments, format);
	size = vsnprintf(text, sizeof(text), format, arguments);
	va_end(arguments);
	host->print(text, MIN(size, sizeof(text) - 1));
	return size;
}

int
vprintf(const char *format, va_list arguments)
{
	char text[512];
	int size = vsnprintf(text, sizeof(text), format, arguments);

	host->print(text, MIN(size, sizeof(text) - 1));
	return size;
}

void
panic(const char *format, ...)
{
	char text[512];
	va_list arguments;
	int size;

	va_start(arguments, format);
	size = vsnprintf(text, sizeof(text), format, arguments);
	va_end(arguments);
	host->panic(text, MIN(size, sizeof(text) - 1));
}

void
__assert(const char *kind, const char *file, int line, const char *what)
{
	panic("%sassertion \"%s\" failed: file \"%s\", line %d", kind, what, file, line);
}

/* The one that is called for whatever is in missing.txt. */
void
port_missing(const char *name)
{
	panic("%s is not in windrost", name);
}

void arc4random_buf(void *buffer, size_t size) { host->random(buffer, size); }

u_int32_t
arc4random(void)
{
	u_int32_t value;
	host->random(&value, sizeof(value));
	return value;
}

int
loadfirmware(const char *name, u_char **buffer, size_t *size)
{
	unsigned long length = host->firmware(name, NULL, 0);

	if (length == 0)
		return ENOENT;
	*buffer = malloc(length, M_DEVBUF, M_WAITOK);
	*size = length;
	return host->firmware(name, *buffer, length) == length ? 0 : EIO;
}

/* ---- Programs ---- */

int copyin(const void *from, void *to, size_t size) { return host->copy_in(to, from, size) ? 0 : EFAULT; }
int copyout(const void *from, void *to, size_t size) { return host->copy_out(to, from, size) ? 0 : EFAULT; }

/* Nobody has the powers of the administrator of a Linux. */
int suser(struct proc *p) { return EPERM; }

/* Nothing of the driver is waited for with files: whoever asks for it uses the calls that wait. */
void selwakeup(struct selinfo *info) {}
void knote_locked(struct klist *list, long hint) {}

/* The registers of the processor with kinds of memory: here each page says its own, and that is enough. */
struct mem_range_desc;
int mem_range_attr_set(struct mem_range_desc *range, int *action) { return EOPNOTSUPP; }

/* ---- Objects of memory ---- */

void
uvm_obj_init(struct uvm_object *object, const struct uvm_pagerops *ops, int references)
{
	memset(object, 0, sizeof(*object));
	object->pgops = ops;
	object->uo_refs = references;
}

void uvm_obj_destroy(struct uvm_object *object) {}

/* Its memory does not go to disk: TTM keeps it if there is nowhere to put it. */
struct uvm_object *uao_create(vsize_t size, int flags) { return NULL; }
void uao_detach(struct uvm_object *object) {}

/* That of the card has no `vm_page`. */
void uvm_page_physload(paddr_t a, paddr_t b, paddr_t c, paddr_t d, int flags) {}

struct vm_page *
uvm_atopg(vaddr_t va)
{
	paddr_t pa;
	struct vm_page *page = NULL;

	if (pmap_extract(pmap_kernel(), va, &pa))
		page = PHYS_TO_VM_PAGE(pa);
	KASSERT(page != NULL);
	return page;
}

/* ---- PCI ---- */

struct bus_dma_tag pci_bus_dma_tag = {
	NULL,
	_bus_dmamap_create, _bus_dmamap_destroy, _bus_dmamap_load, _bus_dmamap_load_mbuf,
	_bus_dmamap_load_uio, _bus_dmamap_load_raw, _bus_dmamap_unload, _bus_dmamap_sync,
	_bus_dmamem_alloc, _bus_dmamem_alloc_range, _bus_dmamem_free, _bus_dmamem_map,
	_bus_dmamem_unmap, _bus_dmamem_mmap,
};

/* The place, as in the ports of PCI: bus, device and function from bit 8 on. */
pcitag_t
pci_make_tag(pci_chipset_tag_t pc, int bus, int device, int function)
{
	return bus << 16 | device << 11 | function << 8;
}

void
pci_decompose_tag(pci_chipset_tag_t pc, pcitag_t tag, int *bus, int *device, int *function)
{
	if (bus != NULL)
		*bus = tag >> 16 & 0xff;
	if (device != NULL)
		*device = tag >> 11 & 0x1f;
	if (function != NULL)
		*function = tag >> 8 & 7;
}

pcireg_t
pci_conf_read(pci_chipset_tag_t pc, pcitag_t tag, int reg)
{
	return host->pci_read(tag, reg);
}

void
pci_conf_write(pci_chipset_tag_t pc, pcitag_t tag, int reg, pcireg_t value)
{
	host->pci_write(tag, reg, value);
}

int
pci_get_capability(pci_chipset_tag_t pc, pcitag_t tag, int wanted, int *offset, pcireg_t *value)
{
	pcireg_t reg = pci_conf_read(pc, tag, PCI_COMMAND_STATUS_REG);
	int at, left = 48;

	if (!(reg & PCI_STATUS_CAPLIST_SUPPORT))
		return 0;
	at = PCI_CAPLIST_PTR(pci_conf_read(pc, tag, PCI_CAPLISTPTR_REG));
	for (; at != 0 && left != 0; left--) {
		reg = pci_conf_read(pc, tag, at);
		if (PCI_CAPLIST_CAP(reg) == wanted) {
			if (offset != NULL)
				*offset = at;
			if (value != NULL)
				*value = reg;
			return 1;
		}
		at = PCI_CAPLIST_NEXT(reg);
	}
	return 0;
}

pcireg_t
pci_mapreg_type(pci_chipset_tag_t pc, pcitag_t tag, int reg)
{
	pcireg_t value = pci_conf_read(pc, tag, reg);
	return value & PCI_MAPREG_TYPE_IO ? PCI_MAPREG_TYPE_IO
	    : value & (PCI_MAPREG_TYPE_MASK | PCI_MAPREG_MEM_TYPE_MASK);
}

int
pci_mapreg_info(pci_chipset_tag_t pc, pcitag_t tag, int reg, pcireg_t type, bus_addr_t *base,
    bus_size_t *size, int *flags)
{
	int is_long = PCI_MAPREG_MEM_TYPE(type) == PCI_MAPREG_MEM_TYPE_64BIT;
	pcireg_t command, low, high = 0, low_mask, high_mask = ~0;
	uint64_t mask;

	if (PCI_MAPREG_TYPE(type) != PCI_MAPREG_TYPE_MEM)
		return EINVAL;
	/* While its size is asked for, it must not answer at any address. */
	command = pci_conf_read(pc, tag, PCI_COMMAND_STATUS_REG);
	pci_conf_write(pc, tag, PCI_COMMAND_STATUS_REG,
	    command & 0xffff & ~(PCI_COMMAND_MEM_ENABLE | PCI_COMMAND_IO_ENABLE));
	low = pci_conf_read(pc, tag, reg);
	pci_conf_write(pc, tag, reg, ~0);
	low_mask = pci_conf_read(pc, tag, reg);
	pci_conf_write(pc, tag, reg, low);
	if (is_long) {
		high = pci_conf_read(pc, tag, reg + 4);
		pci_conf_write(pc, tag, reg + 4, ~0);
		high_mask = pci_conf_read(pc, tag, reg + 4);
		pci_conf_write(pc, tag, reg + 4, high);
	}
	pci_conf_write(pc, tag, PCI_COMMAND_STATUS_REG, command & 0xffff);
	mask = (uint64_t)high_mask << 32 | (low_mask & PCI_MAPREG_MEM_ADDR_MASK);
	if ((low_mask & PCI_MAPREG_MEM_ADDR_MASK) == 0 && (!is_long || high_mask == 0))
		return ENOENT;
	if (base != NULL)
		*base = (uint64_t)high << 32 | (low & PCI_MAPREG_MEM_ADDR_MASK);
	if (size != NULL)
		*size = mask & -mask;
	if (flags != NULL)
		*flags = low & PCI_MAPREG_MEM_PREFETCHABLE_MASK ? BUS_SPACE_MAP_PREFETCHABLE : 0;
	return 0;
}

int
pci_mapreg_map(struct pci_attach_args *pa, int reg, pcireg_t type, int flags, bus_space_tag_t *tag,
    bus_space_handle_t *handle, bus_addr_t *base, bus_size_t *size, bus_size_t most)
{
	bus_addr_t start;
	bus_size_t length;
	int error = pci_mapreg_info(pa->pa_pc, pa->pa_tag, reg, type, &start, &length, NULL);

	if (error)
		return error;
	if (most != 0 && length > most)
		length = most;
	error = bus_space_map(pa->pa_memt, start, length, flags, handle);
	if (error)
		return error;
	if (tag != NULL)
		*tag = pa->pa_memt;
	if (base != NULL)
		*base = start;
	if (size != NULL)
		*size = length;
	return 0;
}

/* Nobody else gives out the addresses of the devices: there is nothing to record. */
struct extent *
extent_create(char *name, u_long start, u_long end, int type, caddr_t storage, size_t size,
    int flags)
{
	return NULL;
}
int extent_alloc_region(struct extent *map, u_long start, u_long size, int flags) { return 0; }

int
bus_space_map(bus_space_tag_t tag, bus_addr_t address, bus_size_t size, int flags,
    bus_space_handle_t *handle)
{
	return _bus_space_map(tag, address, size, flags, handle);
}

void
bus_space_unmap(bus_space_tag_t tag, bus_space_handle_t handle, bus_size_t size)
{
	vaddr_t start = trunc_page(handle), end = round_page(handle + size);

	if (tag != X86_BUS_SPACE_MEM)
		return;
	pmap_kremove(start, end - start);
	km_free((void *)start, end - start, &kv_any, &kp_none);
}

struct listener {
	int (*function)(void *);
	void *argument;
};

static void
attend(void *data)
{
	struct listener *listener = data;
	/* What it interrupts may be one of the driver's threads, going to sleep. */
	listener->function(listener->argument);
}

int
pci_intr_map_msi(struct pci_attach_args *pa, pci_intr_handle_t *handle)
{
	if (!pci_get_capability(pa->pa_pc, pa->pa_tag, PCI_CAP_MSI, NULL, NULL) &&
	    !pci_get_capability(pa->pa_pc, pa->pa_tag, PCI_CAP_MSIX, NULL, NULL))
		return 1;
	memset(handle, 0, sizeof(*handle));
	handle->tag = pa->pa_tag;
	return 0;
}

/* Only messages. */
int pci_intr_map(struct pci_attach_args *pa, pci_intr_handle_t *handle) { return 1; }
const char *pci_intr_string(pci_chipset_tag_t pc, pci_intr_handle_t handle) { return "msi"; }

void *
pci_intr_establish(pci_chipset_tag_t pc, pci_intr_handle_t handle, int level,
    int (*function)(void *), void *argument, const char *name)
{
	struct listener *listener = malloc(sizeof(*listener), M_DEVBUF, M_WAITOK);

	listener->function = function;
	listener->argument = argument;
	if (host->listen(handle.tag, attend, listener))
		return listener;
	free(listener, M_DEVBUF, 0);
	return NULL;
}

/* The kernel keeps calling: from now on, nothing. */
static int ignore(void *unused) { return 0; }

void
pci_intr_disestablish(pci_chipset_tag_t pc, void *cookie)
{
	((struct listener *)cookie)->function = ignore;
}

void pci_disable_legacy_vga(struct device *device) {}

/* ---- Devices ---- */

/* As it is done after the disk: here it is already there. */
void
config_mountroot(struct device *device, void (*function)(struct device *))
{
	function(device);
}

int config_detach(struct device *device, int flags) { return 0; }
int pci_probe_device(struct pci_softc *sc, pcitag_t tag,
    int (*match)(struct pci_attach_args *), struct pci_attach_args *pa) { return 0; }

/* ---- Start ---- */

int
port_start(const struct host *given)
{
	u_int eax, words[4], i;

	if (given->version != HOST_VERSION)
		return 0;
	host = given;
	CPUID(0, eax, words[0], words[2], words[1]);
	memcpy(cpu_vendor, words, 12);
	CPUID(1, eax, words[0], words[1], words[2]);
	/* `cpu_ecxfeature` stays at zero: without SSE there is no need to save the registers of anybody. */
	for (i = 0; i < nitems(port_processors); i++) {
		struct cpu_info *ci = &port_processors[i];
		ci->ci_self = ci;
		ci->ci_cpuid = i;
		ci->ci_signature = eax;
		ci->ci_family = (eax >> 8 & 15) + ((eax >> 8 & 15) == 15 ? eax >> 20 & 255 : 0);
		ci->ci_model = (eax >> 4 & 15) + (eax >> 12 & 0xf0);
	}
	set_up_thread(&nobody, "nobody");
	if (!start_pages())
		return 0;
	x86_bus_space_init();
	cold = 0;
	if (kthread_create(timeout_thread, NULL, NULL, "timeouts"))
		return 0;
	taskq_init();
	return 1;
}
