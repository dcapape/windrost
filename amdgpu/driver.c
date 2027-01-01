/*
 * The door of the graphics driver: how it is started, and how it is checked without a card.
 */
#include <sys/param.h>
#include <sys/systm.h>
#include <sys/kernel.h>
#include <sys/device.h>
#include <sys/malloc.h>
#include <sys/proc.h>
#include <machine/bus.h>
#include <dev/acpi/acpireg.h>
#include <dev/acpi/acpivar.h>
#include <dev/acpi/amltypes.h>
#include <dev/acpi/dsdt.h>
#include <dev/pci/pcireg.h>
#include <dev/pci/pcivar.h>
#include <dev/pci/ppbreg.h>

#include <linux/completion.h>
#include <linux/highmem.h>
#include <linux/delay.h>
#include <linux/dma-fence.h>
#include <linux/dma-resv.h>
#include <linux/dma-mapping.h>
#include <linux/slab.h>
#include <linux/vmalloc.h>
#include <linux/wait.h>
#include <linux/workqueue.h>
#include <linux/xarray.h>
#include <drm/drm_device.h>
#include <drm/drm_drv.h>
#include <drm/drm_mm.h>
#include <drm/gpu_scheduler.h>

#include "amdgpu.h"
#include "chip.h"
#include "host.h"
#include "program.h"

extern const struct cfattach amdgpu_ca, drm_ca;
extern struct cfdriver drm_cd, amdgpu_cd;

void drm_linux_init(void);
int port_start(const struct host *);
void port_tick(void);

int amdgpu_probe(struct device *, void *, void *);

/* ---- The devices, which in OpenBSD are given out by `config` ---- */

static struct pci_softc bus;
static pcitag_t place_of_card;
extern const struct host *host;

/*
 * Of ACPI, only the table where the firmware leaves the BIOS of the card: in the integrated ones it is
 * nowhere else. Its methods are not run.
 */
struct acpi_softc *acpi_softc;

static void
start_acpi(void)
{
	static struct acpi_softc softc;
	static struct acpi_fadt fadt;
	static struct acpi_q entry;

	softc.sc_fadt = &fadt;
	SIMPLEQ_INIT(&softc.sc_tables);
	if (host->vfct != NULL) {
		entry.q_table = (void *)host->vfct;
		SIMPLEQ_INSERT_TAIL(&softc.sc_tables, &entry, q_next);
	}
	acpi_softc = &softc;
}

struct aml_node *acpi_find_pci(pci_chipset_tag_t pc, pcitag_t tag) { return NULL; }
struct aml_node *aml_searchname(struct aml_node *node, const void *name) { return NULL; }
const char *aml_nodename(struct aml_node *node) { return ""; }
void aml_freevalue(struct aml_value *value) {}
void aml_register_notify(struct aml_node *node, const char *name,
    int (*function)(struct aml_node *, int, void *), void *argument, int flags) {}

int
aml_evalnode(struct acpi_softc *sc, struct aml_node *node, int count, struct aml_value *arguments,
    struct aml_value *result)
{
	return -1;
}

/* The driver looks for its devices in its list: there is only one of each. */
static struct device *
add_device(struct cfdriver *driver, const char *name, size_t size)
{
	static void *lists[2][1];
	int which = driver == &amdgpu_cd;
	struct device *device = malloc(size, M_DEVBUF, M_WAITOK | M_ZERO);

	strlcpy(device->dv_xname, name, sizeof(device->dv_xname));
	lists[which][0] = device;
	driver->cd_devs = lists[which];
	driver->cd_ndevs = 1;
	return device;
}

/* The only thing that hangs from the driver here is `drm`. */
struct device *
config_found_sm(struct device *parent, void *aux, cfprint_t print, cfmatch_t match)
{
	static struct cfdata data;
	struct device *device = add_device(&drm_cd, "drm0", drm_ca.ca_devsize);

	data.cf_attach = &drm_ca;
	data.cf_driver = &drm_cd;
	device->dv_parent = parent;
	device->dv_cfdata = &data;
	(*drm_ca.ca_attach)(parent, device, aux);
	return device;
}

/*
 * How much of the beginning of the memory of the card is not to be touched, because the screen of the
 * bootloader is there.
 */
psize_t
efifb_stolen(void)
{
	bus_addr_t base;
	bus_size_t size;
	pcireg_t type = pci_mapreg_type(NULL, place_of_card, PCI_MAPREG_START);

	if (pci_mapreg_info(NULL, place_of_card, PCI_MAPREG_START, type, &base, &size, NULL) ||
	    host->screen < base || host->screen >= base + size)
		return 0;
	return round_page(host->screen - base + host->screen_size);
}

static void
describe(struct pci_attach_args *pa, pcitag_t tag)
{
	int number, device, function;

	pci_decompose_tag(NULL, tag, &number, &device, &function);
	memset(pa, 0, sizeof(*pa));
	pa->pa_iot = X86_BUS_SPACE_IO;
	pa->pa_memt = X86_BUS_SPACE_MEM;
	pa->pa_dmat = &pci_bus_dma_tag;
	pa->pa_flags = PCI_FLAGS_IO_ENABLED | PCI_FLAGS_MEM_ENABLED | PCI_FLAGS_MSI_ENABLED;
	pa->pa_bus = number;
	pa->pa_device = device;
	pa->pa_function = function;
	pa->pa_tag = tag;
	pa->pa_id = pci_conf_read(NULL, tag, PCI_ID_REG);
	pa->pa_class = pci_conf_read(NULL, tag, PCI_CLASS_REG);
}

/* The bridge that leads to that bus. */
static pcitag_t *
find_bridge(int wanted)
{
	static pcitag_t tag;
	int number, device, function;

	for (number = 0; number < wanted; number++) {
		for (device = 0; device < 32; device++) {
			for (function = 0; function < 8; function++) {
				tag = pci_make_tag(NULL, number, device, function);
				if (pci_conf_read(NULL, tag, PCI_ID_REG) == ~0U)
					continue;
				if (PCI_HDRTYPE_TYPE(pci_conf_read(NULL, tag, PCI_BHLC_REG)) == 1 &&
				    (pci_conf_read(NULL, tag, PPB_REG_BUSINFO) >> 8 & 0xff) == wanted)
					return &tag;
			}
		}
	}
	return NULL;
}

static int
knows(unsigned int id)
{
	struct pci_attach_args pa = { .pa_id = id };

	return amdgpu_probe(NULL, NULL, &pa) != 0;
}

static struct device *card;

static int
attach(unsigned int place, int with_screen)
{
	struct pci_attach_args pa;
	int error;

	if (card != NULL || !port_enter("amdgpu"))
		return EBUSY;
	describe(&pa, place);
	start_acpi();
	place_of_card = place;
	bus.sc_memt = pa.pa_memt;
	bus.sc_iot = pa.pa_iot;
	bus.sc_dmat = pa.pa_dmat;
	bus.sc_bus = pa.pa_bus;
	strlcpy(bus.sc_dev.dv_xname, "pci0", sizeof(bus.sc_dev.dv_xname));
	bus.sc_bridgetag = pa.pa_bridgetag = find_bridge(pa.pa_bus);
	LIST_INIT(&bus.sc_devs);

	/* Otherwise the screen stays as the bootloader leaves it: only drawing. */
	amdgpu_dc = with_screen;

	card = add_device(&amdgpu_cd, "amdgpu0", amdgpu_ca.ca_devsize);
	card->dv_parent = &bus.sc_dev;
	(*amdgpu_ca.ca_attach)(&bus.sc_dev, card, &pa);
	/* It does not say so in any other way. */
	error = ((struct amdgpu_device *)card)->ddev.registered ? 0 : EIO;
	/* Without screens it still draws. */
	if (error == 0 && with_screen)
		(void)screen_start(&((struct amdgpu_device *)card)->ddev);
	port_leave();
	return error;
}

/* What Linux does in `amdgpu_pci_shutdown`, so that the next system finds the card at rest. */
static void
stop(void)
{
	struct amdgpu_device *device = (struct amdgpu_device *)card;

	if (card == NULL || !device->ddev.registered || !port_enter("amdgpu"))
		return;
	device->mp1_state = PP_MP1_STATE_UNLOAD;
	amdgpu_device_ip_suspend(device);
	device->mp1_state = PP_MP1_STATE_NONE;
	port_leave();
}

/* ---- The check ---- */

#define CHECK(what) do {						\
	if (!(what)) {							\
		printf("driver: failed at %d: %s\n", __LINE__, #what);	\
		return 1;						\
	}								\
} while (0)

struct job {
	struct work_struct work;
	struct delayed_work later;
	struct completion done;
	atomic_t count;
};

static void
work_once(struct work_struct *work)
{
	struct job *job = container_of(work, struct job, work);
	if (atomic_inc_return(&job->count) == 100)
		complete(&job->done);
}

static void
work_later(struct work_struct *work)
{
	complete(&container_of(work, struct job, later.work)->done);
}

static int
check_memory(void)
{
	struct vm_page *page, *several[64];
	static char *pieces[4096];
	int at_page = 0;
	char *memory, *view;
	dma_addr_t address;
	int i;

	memory = kzalloc(100, GFP_KERNEL);
	CHECK(memory != NULL && memory[0] == 0 && memory[99] == 0);
	memset(memory, 1, 100);
	kfree(memory);

	/* Of all sizes: the data of some of them starts at a page by chance. */
	for (i = 0; i < nitems(pieces); i++) {
		pieces[i] = kmalloc(i % 64 * 16 + 16, GFP_KERNEL);
		CHECK(pieces[i] != NULL);
		memset(pieces[i], i, i % 64 * 16 + 16);
	}
	for (i = 0; i < nitems(pieces); i++) {
		CHECK(pieces[i][0] == (char)i);
		at_page += ((vaddr_t)pieces[i] & PAGE_MASK) == 0;
		kfree(pieces[i]);
	}
	CHECK(at_page > 0);

	memory = vmalloc(300000);
	CHECK(memory != NULL && ((vaddr_t)memory & PAGE_MASK) == 0);
	memset(memory, 2, 300000);
	vfree(memory);

	page = alloc_pages(GFP_KERNEL | __GFP_ZERO | __GFP_DMA32, 3);
	CHECK(page != NULL && page_to_phys(page) + 8 * PAGE_SIZE <= 1UL << 32);
	CHECK(page_to_phys(&page[7]) == page_to_phys(page) + 7 * PAGE_SIZE);
	CHECK(PHYS_TO_VM_PAGE(page_to_phys(page) + 5) == page);
	__free_pages(page, 3);
	CHECK(PHYS_TO_VM_PAGE(page_to_phys(page)) == NULL);

	for (i = 0; i < nitems(several); i++) {
		several[i] = alloc_page(GFP_KERNEL);
		CHECK(several[i] != NULL);
	}
	view = vmap(several, nitems(several), 0, PAGE_KERNEL);
	CHECK(view != NULL);
	for (i = 0; i < nitems(several); i++) {
		view[i * PAGE_SIZE + 7] = i;
		CHECK(((char *)kmap(several[i]))[7] == i);
	}
	vunmap(view, nitems(several) * PAGE_SIZE);
	for (i = 0; i < nitems(several); i++)
		__free_page(several[i]);
	(void)address;
	return 0;
}

static int
check_time(void)
{
	struct job job;
	unsigned long before;
	int i;

	init_completion(&job.done);
	atomic_set(&job.count, 0);
	INIT_WORK(&job.work, work_once);
	INIT_DELAYED_WORK(&job.later, work_later);

	for (i = 0; i < 100; i++) {
		schedule_work(&job.work);
		flush_work(&job.work);
	}
	CHECK(wait_for_completion_timeout(&job.done, HZ) != 0);
	CHECK(atomic_read(&job.count) == 100);

	/* In ticks, as it is asked for: a virtual machine may give several late ones together. */
	before = jiffies;
	reinit_completion(&job.done);
	schedule_delayed_work(&job.later, msecs_to_jiffies(50));
	CHECK(wait_for_completion_timeout(&job.done, HZ) != 0);
	CHECK(jiffies - before >= msecs_to_jiffies(40));

	/* And one that nobody finishes. */
	reinit_completion(&job.done);
	before = jiffies;
	CHECK(wait_for_completion_timeout(&job.done, msecs_to_jiffies(30)) == 0);
	before = jiffies - before;
	CHECK(before >= msecs_to_jiffies(20) && before < 2 * HZ);

	schedule_delayed_work(&job.later, HZ * 60);
	CHECK(cancel_delayed_work_sync(&job.later));

	before = ktime_get_ns();
	udelay(200);
	before = ktime_get_ns() - before;
	CHECK(before >= 200000 && before < 100 * NSEC_PER_MSEC);
	return 0;
}

/* A card that finishes each job a while after getting it. */
struct pretend_job {
	struct drm_sched_job base;
	struct dma_fence fence;
	struct delayed_work finish;
};
static struct mutex pretend_lock = MUTEX_INITIALIZER(IPL_TTY);
static atomic_t pretend_ran, pretend_freed;

static const char *pretend_name(struct dma_fence *fence) { return "pretend"; }
/* They are inside the jobs, which stay. */
static void pretend_release(struct dma_fence *fence) {}
static const struct dma_fence_ops pretend_fence = {
	.release = pretend_release,
	.get_driver_name = pretend_name,
	.get_timeline_name = pretend_name,
};

static void
pretend_finish(struct work_struct *work)
{
	struct pretend_job *job = container_of(work, struct pretend_job, finish.work);
	dma_fence_signal(&job->fence);
	dma_fence_put(&job->fence);
}

static struct dma_fence *
pretend_run(struct drm_sched_job *base)
{
	struct pretend_job *job = container_of(base, struct pretend_job, base);

	dma_fence_init(&job->fence, &pretend_fence, &pretend_lock, 77, atomic_inc_return(&pretend_ran));
	dma_fence_get(&job->fence);
	INIT_DELAYED_WORK(&job->finish, pretend_finish);
	schedule_delayed_work(&job->finish, 1);
	return &job->fence;
}

static void
pretend_free(struct drm_sched_job *base)
{
	drm_sched_job_cleanup(base);
	atomic_inc(&pretend_freed);
}

static enum drm_gpu_sched_stat
pretend_late(struct drm_sched_job *base)
{
	printf("driver: a pretend job did not finish\n");
	return DRM_GPU_SCHED_STAT_RESET;
}

static const struct drm_sched_backend_ops pretend_ops = {
	.run_job = pretend_run,
	.free_job = pretend_free,
	.timedout_job = pretend_late,
};

int drm_sched_fence_slab_init(void);

static int
check_scheduler(void)
{
	static struct drm_gpu_scheduler scheduler;
	static struct drm_sched_entity entity;
	static struct pretend_job jobs[32];
	struct drm_gpu_scheduler *list[] = { &scheduler };
	const struct drm_sched_init_args args = {
		.ops = &pretend_ops,
		.num_rqs = DRM_SCHED_PRIORITY_COUNT,
		.credit_limit = 4,
		.timeout = 5 * HZ,
		.name = "pretend",
	};
	struct dma_fence *last = NULL;
	int i;

	(void)drm_sched_fence_slab_init();
	CHECK(drm_sched_init(&scheduler, &args) == 0);
	CHECK(drm_sched_entity_init(&entity, DRM_SCHED_PRIORITY_NORMAL, list, 1, NULL) == 0);
	for (i = 0; i < nitems(jobs); i++) {
		CHECK(drm_sched_job_init(&jobs[i].base, &entity, 1, NULL, 1) == 0);
		drm_sched_job_arm(&jobs[i].base);
		dma_fence_put(last);
		last = dma_fence_get(&jobs[i].base.s_fence->finished);
		drm_sched_entity_push_job(&jobs[i].base);
	}
	CHECK(dma_fence_wait_timeout(last, false, 10 * HZ) > 0);
	dma_fence_put(last);
	CHECK(atomic_read(&pretend_ran) == nitems(jobs));
	for (i = 0; i < 100 && atomic_read(&pretend_freed) != nitems(jobs); i++)
		tsleep_nsec(&jobs, PWAIT, "jobs", MSEC_TO_NSEC(10));
	CHECK(atomic_read(&pretend_freed) == nitems(jobs));
	return 0;
}

/*
 * The whole start of `amdgpu` with the card of a Ryzen 6000 that has nothing behind: its registers and
 * its memory are ordinary memory, with zeros. It has to say that it does not work, and nothing else.
 */
#define PRETEND_MEMORY (64UL << 20)
#define PRETEND_REGISTERS (512UL << 10)
#define PRETEND_BELLS (2UL << 20)
/* Where there is nothing, unless the computer has a BIOS for one: then, where that one says. */
static pcitag_t pretend_place = 0x00ff00;
static u_int32_t pretend_configuration[64];
static u_int32_t pretend_sizes[64];

static unsigned int
pretend_read(unsigned int place, unsigned int reg)
{
	return place == pretend_place && reg < 256 ? pretend_configuration[reg / 4] : ~0U;
}

static void
pretend_write(unsigned int place, unsigned int reg, unsigned int value)
{
	if (place != pretend_place || reg >= 256)
		return;
	if (reg == PCI_COMMAND_STATUS_REG)
		value = (value & 0xffff) | (pretend_configuration[reg / 4] & 0xffff0000);
	else if (pretend_sizes[reg / 4] != 0)
		value = (value & pretend_sizes[reg / 4]) | (pretend_configuration[reg / 4] & 15);
	else if (reg >= PCI_MAPREG_START && reg < 0x34)
		return;
	pretend_configuration[reg / 4] = value;
}

static int
pretend_listen(unsigned int place, void (*function)(void *), void *argument)
{
	chip_listen(function, argument);
	return 1;
}

/* The started driver, in the memory that it manages: from that of the computer to that of the card, and back. */
static int
check_copies(struct amdgpu_device *adev)
{
	enum { SIZE = 3 << 20 };
	static const u32 domains[] = {
		AMDGPU_GEM_DOMAIN_GTT, AMDGPU_GEM_DOMAIN_VRAM, AMDGPU_GEM_DOMAIN_GTT,
	};
	struct amdgpu_ring *ring = adev->mman.buffer_funcs_ring;
	struct amdgpu_bo *pieces[nitems(domains)] = {};
	u64 places[nitems(domains)];
	u32 *views[nitems(domains)];
	struct dma_fence *fence;
	int i, j;

	for (i = 0; i < nitems(domains); i++) {
		CHECK(amdgpu_bo_create_kernel(adev, SIZE, PAGE_SIZE, domains[i], &pieces[i], &places[i],
		    (void **)&views[i]) == 0);
		for (j = 0; j < SIZE / 4; j++)
			views[i][j] = i == 0 ? j * 2654435761U : 0;
	}
	for (i = 0; i + 1 < nitems(domains); i++) {
		fence = NULL;
		CHECK(amdgpu_copy_buffer(ring, places[i], places[i + 1], SIZE, NULL, &fence, false, true,
		    0) == 0);
		CHECK(dma_fence_wait_timeout(fence, false, 5 * HZ) > 0);
		dma_fence_put(fence);
	}
	for (i = 1; i < nitems(domains); i++) {
		for (j = 0; j < SIZE / 4 && views[i][j] == j * 2654435761U; j++)
			;
		CHECK(j == SIZE / 4);
	}
	for (i = 0; i < nitems(domains); i++)
		amdgpu_bo_free_kernel(&pieces[i], &places[i], (void **)&views[i]);
	return 0;
}

/* When there is nothing to draw, the chip is told that it can turn that part off, and before drawing, that it
 * cannot. */
static int
check_rest(struct amdgpu_device *adev)
{
	static int never;
	int i;

	for (i = 0; i < 300 && !chip_may_rest(); i++)
		tsleep_nsec(&never, PWAIT, "rest", MSEC_TO_NSEC(10));
	CHECK(chip_may_rest());
	amdgpu_gfx_off_ctrl(adev, false);
	CHECK(!chip_may_rest());
	amdgpu_gfx_off_ctrl(adev, true);
	for (i = 0; i < 300 && !chip_may_rest(); i++)
		tsleep_nsec(&never, PWAIT, "rest", MSEC_TO_NSEC(10));
	CHECK(chip_may_rest());
	printf("driver: it rests when there is nothing to draw\n");
	return 0;
}

static int
check_work(struct amdgpu_device *adev)
{
	int i, ready = 0;

	/* It checks the queues by itself a while after starting: now. */
	flush_delayed_work(&adev->delayed_init_work);
	for (i = 0; i < adev->num_rings; i++) {
		printf("driver: queue %s%s\n", adev->rings[i]->name,
		    adev->rings[i]->sched.ready ? "" : " does not work");
		ready += adev->rings[i]->sched.ready;
	}
	/* The one that manages the others is not for anybody else. */
	CHECK(adev->accel_working && ready >= adev->num_rings - 1);
	CHECK(check_copies(adev) == 0);
	return check_rest(adev);
}

/* A wait with a lock taken, which turns interrupts off, in the processor that counts the time of the kernel. */
static int
check_wait(void)
{
	static struct mutex lock = MUTEX_INITIALIZER(IPL_HIGH);
	static int never;
	uint64_t start, passed;
	int i;

	for (i = 0; i < 500; i++) {
		mtx_enter(&lock);
		if (curcpu()->ci_cpuid == 0) {
			start = host->uptime();
			delay(35000);
			passed = host->uptime() - start;
			mtx_leave(&lock);
			CHECK(passed >= 35000000 && passed < 1000000000);
			return 0;
		}
		mtx_leave(&lock);
		tsleep_nsec(&never, PWAIT, "wait", MSEC_TO_NSEC(1));
	}
	printf("driver: never in the first processor, the wait is not checked\n");
	return 0;
}

static int
check_start(void)
{
	static struct host pretend;
	const struct host *real = host;
	unsigned long long memory, registers, bells;
	u_int32_t *configuration = pretend_configuration;
	int error;

	CHECK(port_enter("test") != 0);
	error = check_wait();
	port_leave();
	CHECK(error == 0);
	/* Aligned to their size, as those of PCI. */
	memory = real->frames(2 * atop(PRETEND_MEMORY), 1UL << 32);
	registers = real->frames(2 * atop(PRETEND_REGISTERS), 1UL << 32);
	bells = real->frames(2 * atop(PRETEND_BELLS), 1UL << 32);
	CHECK(memory != HOST_NOTHING && registers != HOST_NOTHING && bells != HOST_NOTHING);
	memory = roundup(memory, PRETEND_MEMORY);
	registers = roundup(registers, PRETEND_REGISTERS);
	bells = roundup(bells, PRETEND_BELLS);
	/* What was there before is not of the card. */
	memset((void *)(real->direct + memory), 0, PRETEND_MEMORY);
	memset((void *)(real->direct + registers), 0, PRETEND_REGISTERS);
	memset((void *)(real->direct + bells), 0, PRETEND_BELLS);
	configuration[0x00 / 4] = 0x16811002;
	configuration[0x04 / 4] = 0x00100007;
	configuration[0x08 / 4] = 0x03000001;
	configuration[0x10 / 4] = memory | 0xc;
	configuration[0x18 / 4] = bells | 0xc;
	configuration[0x24 / 4] = registers;
	configuration[0x2c / 4] = 0x16811002;
	configuration[0x34 / 4] = 0x40;
	configuration[0x40 / 4] = 0x00800005;
	pretend_sizes[0x10 / 4] = ~(PRETEND_MEMORY - 1);
	pretend_sizes[0x14 / 4] = ~0U;
	pretend_sizes[0x18 / 4] = ~(PRETEND_BELLS - 1);
	pretend_sizes[0x1c / 4] = ~0U;
	pretend_sizes[0x24 / 4] = ~(PRETEND_REGISTERS - 1);

	pretend = *real;
	pretend.pci_read = pretend_read;
	pretend.pci_write = pretend_write;
	pretend.listen = pretend_listen;
	if (pretend.vfct == NULL)
		pretend.vfct = chip_bios(pretend_place >> 16, pretend_place >> 11 & 31, pretend_place >> 8 & 7);
	else
		pretend_place = chip_place(pretend.vfct);
	printf("driver: the BIOS is %s, for %x\n", real->vfct == NULL ? "the pretend one" : "that of a card",
	    pretend_place);
	host = &pretend;
	chip_start(memory, PRETEND_MEMORY, registers, bells);
	/* The pretend BIOS says nothing of screens. */
	error = attach(pretend_place, real->vfct != NULL);
	chip_describe();
	printf("driver: the pretend card ends with %d\n", error);
	CHECK(error == 0);
	CHECK(port_enter("test") != 0);
	error = check_work((struct amdgpu_device *)card);
	port_leave();
	chip_describe();
	CHECK(error == 0);
	stop();
	printf("driver: stopped\n");
	return 0;
}

static int
test(void)
{
	int failed;

	if (!port_enter("test"))
		return EBUSY;
	/* The queues of Linux, which the first card creates. */
	if (system_wq == NULL)
		drm_linux_init();
	printf("driver: checking the layer\n");
	failed = check_memory() || check_time() || check_float() || check_scheduler() ||
	    check_modes();
	port_leave();
	/* It enters by itself, as the kernel does. */
	return failed || check_start();
}

__attribute__((used)) const struct driver mios_driver = {
	.version = HOST_VERSION,
	.start = port_start,
	.tick = port_tick,
	.test = test,
	.knows = knows,
	.attach = attach,
	.pretend = pretend_card,
	.stop = stop,
	.sizes = screen_sizes,
	.resize = screen_set,
	.picture = screen_picture,
	.open = program_open,
	.close = program_close,
	.control = program_control,
	.look = program_look,
	.forget = program_forget,
	.fault = program_fault,
};
