//! The processors: what each one has of its own, how those that do not boot the system are started
//! and how they notify each other.
//!
//! Inside the kernel, GS points to the data of the current processor. In user mode it points to the
//! thread's environment block, and `swapgs` swaps them on each entry and exit (see
//! `interrupts.rs`).

use super::gdt::{self, Segments};
use super::{apic, cpu, interrupts, syscall};
use crate::limine::{self, ProcessorInfo};
use crate::memory::{PAGE_SIZE, paging};
use crate::stack::KernelStack;
use crate::{console, scheduler};
use alloc::boxed::Box;
use core::arch::asm;
use core::cell::UnsafeCell;
use core::hint::spin_loop;
use core::ops::Range;
use core::ptr;
use core::sync::atomic::{AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering, fence};

/// Those that fit in an affinity mask.
pub const MAX: usize = 64;

/// What belongs to one processor.
#[repr(C)]
pub struct Processor {
    // The assembly uses the first three fields.
    /// Its own address: this way it is reached with one read.
    this: AtomicPtr<Processor>,
    /// Kernel stack of the running thread.
    kernel_stack: AtomicU64,
    /// Where `syscall` leaves the program's stack while switching to the kernel's.
    user_stack: AtomicU64,
    index: usize,
    apic_id: AtomicU32,
    /// Page table it has active.
    root: AtomicU64,
    /// How many times it has been asked to forget the cached translations, and up to which it has
    /// complied.
    flushes_wanted: AtomicU64,
    flushes_done: AtomicU64,
    reserved: [u8; 0x184 - 0x40],
    // The drivers read the next two there themselves, because Microsoft's headers do so: the number
    // of the processor and what identifies its thread.
    shown_index: u32,
    thread_object: AtomicU64,
    segments: UnsafeCell<Segments>,
    /// That of its thread, for error messages.
    thread_name: UnsafeCell<&'static str>,
}

/// Distancias desde GS.
pub const KERNEL_STACK: usize = 8;
pub const USER_STACK: usize = 16;

const _: () = assert!(core::mem::offset_of!(Processor, shown_index) == 0x184);
const _: () = assert!(core::mem::offset_of!(Processor, thread_object) == 0x188);

// SAFETY: what the others see are atomics; the rest is only touched by its own processor.
unsafe impl Sync for Processor {}

static FIRST: Processor = Processor::new(0);
static OTHERS: [AtomicPtr<Processor>; MAX] = [const { AtomicPtr::new(ptr::null_mut()) }; MAX];
/// The running ones are the first `COUNT`.
static COUNT: AtomicUsize = AtomicUsize::new(1);
/// The one being started, or zero.
static STARTING: AtomicUsize = AtomicUsize::new(0);
/// Those that have stopped because of a kernel error.
static HALTED: AtomicUsize = AtomicUsize::new(0);

impl Processor {
    const fn new(index: usize) -> Self {
        Self {
            this: AtomicPtr::new(ptr::null_mut()),
            kernel_stack: AtomicU64::new(0),
            user_stack: AtomicU64::new(0),
            index,
            apic_id: AtomicU32::new(0),
            root: AtomicU64::new(0),
            flushes_wanted: AtomicU64::new(0),
            flushes_done: AtomicU64::new(0),
            reserved: [0; _],
            shown_index: index as u32,
            thread_object: AtomicU64::new(0),
            segments: UnsafeCell::new(Segments::new()),
            thread_name: UnsafeCell::new("desconocido"),
        }
    }

    /// Associates it with the processor running this, and sets its segments. `stacks` are those of
    /// the exceptions that can arrive with a broken stack.
    ///
    /// # Safety
    /// Only once for each one, and with interrupts disabled.
    unsafe fn adopt(&'static self, stacks: [u64; 3]) {
        let address = &raw const *self;
        self.this.store(address.cast_mut(), Ordering::Relaxed);
        self.root.store(cpu::cr3(), Ordering::Relaxed);
        // SAFETY: the caller guarantees it. Loading the segments clears the GS base.
        unsafe {
            gdt::init(&mut *self.segments.get(), stacks, self.index);
            cpu::set_kernel_gs(address as u64);
        }
    }

    /// Stack on which the kernel will serve the thread that is about to continue.
    ///
    /// # Safety
    /// It must be the current processor, with interrupts disabled; `top` is the top of the thread's
    /// stack.
    pub unsafe fn set_kernel_stack(&self, top: u64) {
        self.kernel_stack.store(top, Ordering::Relaxed);
        // SAFETY: nobody else touches this processor's segments.
        unsafe { (*self.segments.get()).set_kernel_stack(top) };
    }

    /// Records the name of the thread that is about to continue.
    ///
    /// # Safety
    /// It must be the current processor, with interrupts disabled.
    pub unsafe fn set_thread_name(&self, name: &'static str) {
        // SAFETY: nobody else touches it, and nothing can interrupt it.
        unsafe { *self.thread_name.get() = name };
    }

    /// Records what the drivers know the thread that is about to continue by.
    pub fn set_thread_object(&self, object: u64) {
        self.thread_object.store(object, Ordering::Relaxed);
    }

    /// Name of its thread. It is known without any lock: after an error, the scheduler's may have
    /// been left held by a processor that has already stopped.
    ///
    /// # Safety
    /// The same as that of `set_thread_name`.
    pub unsafe fn thread_name(&self) -> &'static str {
        // SAFETY: nobody else touches it, and nothing can interrupt it.
        unsafe { *self.thread_name.get() }
    }

    /// Changes the active page table, if it is a different one.
    ///
    /// # Safety
    /// It must be the current processor, with interrupts disabled, and `root` a root with the
    /// kernel's upper half.
    pub unsafe fn set_root(&self, root: u64) {
        if self.root.load(Ordering::Relaxed) == root {
            return;
        }
        // It is announced first. Whoever later changes an entry of that table will see it, and
        // notify; whatever was changed before is already read correctly on loading it.
        self.root.store(root, Ordering::SeqCst);
        // SAFETY: the caller guarantees it.
        unsafe { cpu::set_cr3(root) };
    }

    /// Forgets the cached translations, if someone has asked for it.
    fn serve(&self) {
        let wanted = self.flushes_wanted.load(Ordering::SeqCst);
        if self.flushes_done.load(Ordering::Relaxed) != wanted {
            cpu::flush_all();
            // An interrupt may have served a later one meanwhile: that is not taken back, or whoever
            // asked for it would wait forever.
            self.flushes_done.fetch_max(wanted, Ordering::AcqRel);
        }
    }
}

/// Data of the current processor. With interrupts enabled, the thread may already be on another one
/// when it uses them.
pub fn current() -> &'static Processor {
    let pointer: *const Processor;
    // SAFETY: GS points to a `Processor` from the first thing each processor does, and none is
    // freed.
    unsafe {
        asm!("mov {}, gs:[0]", out(reg) pointer, options(nostack, readonly, preserves_flags));
        &*pointer
    }
}

/// Number of the current processor, with the same warning as `current`.
pub fn index() -> usize {
    current().index
}

/// How many are running.
pub fn count() -> usize {
    COUNT.load(Ordering::Acquire)
}

/// Where the devices send their messages: the APIC of the first processor, if its number fits in them.
/// After `start_others`.
pub fn first_apic_id() -> Option<u8> {
    FIRST.apic_id.load(Ordering::Relaxed).try_into().ok()
}

/// One bit for each running processor.
pub fn all() -> u64 {
    u64::MAX >> (MAX - count())
}

/// The identifier of its APIC.
pub fn apic_id(index: usize) -> u32 {
    get(index).apic_id.load(Ordering::Relaxed)
}

fn get(index: usize) -> &'static Processor {
    match index {
        0 => &FIRST,
        // SAFETY: those that have been started have data, which is not freed.
        _ => unsafe { &*OTHERS[index].load(Ordering::Acquire) },
    }
}

/// The very first thing: locks need to know which processor they are on.
///
/// # Safety
/// Only once, at boot and with interrupts disabled.
pub unsafe fn init() {
    // SAFETY: the caller guarantees it.
    unsafe { FIRST.adopt(gdt::first_stacks()) };
}

/// Starts the others. Returns how many there are in total.
pub fn start_others() -> usize {
    const PATIENCE_MS: u64 = 1000;
    FIRST.apic_id.store(apic::id(), Ordering::Relaxed);
    for info in limine::processors() {
        let index = count();
        if info.apic_id == FIRST.apic_id.load(Ordering::Relaxed) || index == MAX {
            continue;
        }
        let processor = Processor::new(index);
        processor.apic_id.store(info.apic_id, Ordering::Relaxed);
        OTHERS[index].store(Box::into_raw(Box::new(processor)), Ordering::Release);
        STARTING.store(index, Ordering::Release);
        info.start(enter);
        // One at a time, so that the numbers come out consecutive.
        let limit = scheduler::deadline(PATIENCE_MS);
        while count() == index {
            let late = scheduler::ticks() >= limit;
            // Whoever changes `STARTING` decides: afterwards it can no longer join.
            if late
                && STARTING
                    .compare_exchange(index, 0, Ordering::AcqRel, Ordering::Relaxed)
                    .is_ok()
            {
                return index;
            }
            spin_loop();
        }
    }
    count()
}

/// Where each of the others begins, on a stack given by Limine and with interrupts disabled.
unsafe extern "C" fn enter(_info: *const ProcessorInfo) -> ! {
    let index = STARTING.load(Ordering::Acquire);
    if index == 0
        || STARTING
            .compare_exchange(index, 0, Ordering::AcqRel, Ordering::Relaxed)
            .is_err()
    {
        cpu::halt(); // ha llegado tarde
    }
    let processor = get(index);
    // SAFETY: it is the boot order, and each processor passes through here once.
    unsafe {
        // Limine's table does not include the stacks: first the kernel's.
        cpu::set_cr3(paging::kernel_root());
        processor.adopt([0; 3]);
        interrupts::load();
        syscall::init();
    }
    let stacks = [(); 3].map(|_| KernelStack::new().expect("sin memoria para las pilas"));
    // SAFETY: nobody else touches these segments. The stacks are never freed.
    unsafe {
        (*processor.segments.get()).set_stacks(stacks.each_ref().map(KernelStack::top));
    }
    core::mem::forget(stacks);
    apic::start_timer();
    scheduler::add_processor();
    COUNT.store(index + 1, Ordering::Release);
    // Until now nobody notified it of changes in the tables.
    fence(Ordering::SeqCst);
    cpu::flush_all();
    scheduler::idle()
}

/// Makes another processor choose a thread again.
pub fn notify(index: usize) {
    apic::send(get(index).apic_id.load(Ordering::Relaxed), interrupts::WAKE);
}

/// Makes no processor remember how some pages of that table were. It must be called after changing
/// them and before giving another use to the memory they had.
pub fn forget(root: u64, pages: Range<u64>) {
    /// With more, it pays to forget everything.
    const FEW: u64 = 32;
    let interrupts = cpu::interrupts_enabled();
    cpu::disable_interrupts();
    let this = current();
    // Kernel addresses are the same in all the tables.
    let of_kernel = pages.start >> 63 != 0;
    let concerns = |other: &Processor| of_kernel || other.root.load(Ordering::SeqCst) == root;
    if concerns(this) {
        if (pages.end - pages.start) / PAGE_SIZE <= FEW {
            pages.step_by(PAGE_SIZE as usize).for_each(cpu::flush_page);
        } else {
            cpu::flush_all();
        }
    }
    // The change must be visible before looking at which table each one uses (see `set_root`).
    fence(Ordering::SeqCst);
    let mut tickets = [0; MAX];
    let others = (0..count()).filter(|&index| index != this.index);
    for index in others.clone() {
        let other = get(index);
        if concerns(other) {
            tickets[index] = other.flushes_wanted.fetch_add(1, Ordering::SeqCst) + 1;
            apic::send(other.apic_id.load(Ordering::Relaxed), interrupts::FORGET);
        }
    }
    for index in others {
        while get(index).flushes_done.load(Ordering::Acquire) < tickets[index] {
            if console::panicking() {
                break; // it may already be stopped
            }
            // The other may be waiting for the same thing from this one.
            this.serve();
            spin_loop();
        }
    }
    if interrupts {
        // SAFETY: estaban activadas.
        unsafe { cpu::enable_interrupts() };
    }
}

/// Serves what the others have asked for. It is called by the interrupt and by whoever waits for
/// something with interrupts disabled.
pub fn serve() {
    current().serve();
}

/// Stops the others forever, whatever state they are in, and waits for them to do so.
pub fn halt_others() {
    let this = index();
    let others = (0..count()).filter(|&index| index != this);
    for index in others.clone() {
        apic::send_nmi(get(index).apic_id.load(Ordering::Relaxed));
    }
    // There is no clock here any more. This is more than enough, and if one does not answer it
    // carries on anyway.
    for _ in 0..100_000_000 {
        if HALTED.load(Ordering::Acquire) >= others.clone().count() {
            break;
        }
        spin_loop();
    }
}

/// What each one does when it is stopped.
pub fn halt() -> ! {
    HALTED.fetch_add(1, Ordering::Release);
    cpu::halt()
}
