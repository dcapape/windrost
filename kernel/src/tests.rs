//! Tests that run inside the kernel. They are chosen by the command line that `cargo xtask test`
//! sets: `prueba=todo` or the name of a provoked failure.

use crate::arch::interrupts::BREAKPOINTS;
use crate::arch::port::{inb, outb};
use crate::arch::processor;
use crate::fs::{self, OpenFile, OpenOptions, setup};
use crate::host::Follower;
use crate::limine;
use crate::memory::user::{AddressSpace, Scatter};
use crate::memory::{PAGE_SIZE, SCRATCH_BASE, frames, heap, paging, phys_to_virt};
use crate::pe::Image;
use crate::println;
use crate::process::Process;
use crate::scheduler::{self, NORMAL, TICKS_PER_SECOND, UserEntry, on_first_processor, spawn};
use crate::stress;
use crate::sync::Mutex;
use crate::time::{self, Date};
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use comun::access;
use comun::nt::{Status, file, integrity, memory};
use comun::random;
use core::arch::asm;
use core::hint::black_box;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub fn run(command: &str) {
    match command {
        "prueba=nucleo" => run_all(&KERNEL),
        "prueba=usuario" => run_all(&USER),
        "prueba=disco" => {
            // In memory there is nothing to wait for.
            if !limine::has(limine::IN_MEMORY) {
                on_first_processor(others_run);
            }
            run_all(&DISK);
        }
        "prueba=disco-sin-dma" => {
            fs::remount_silenced().unwrap();
            run_all(&DISK);
        }
        crate::usb::tests::COMMAND => run_all(&[("unidad de discos USB", crate::usb::tests::disc)]),
        crate::usb::tests::HUBS_COMMAND => {
            run_all(&[("concentradores USB", crate::usb::tests::hubs)]);
        }
        crate::touchpad::tests::COMMAND => {
            run_all(&[("panel táctil", crate::touchpad::tests::pointer)]);
        }
        crate::touch_screen::tests::COMMAND => {
            run_all(&[("pantalla táctil", crate::touch_screen::tests::fingers)]);
        }
        "prueba=corte" => power_cuts(),
        "prueba=esfuerzo" => run_all(&stress::TESTS),
        "prueba=rendimiento" => crate::benchmark::run(),
        "prueba=fallo-pagina" => bad_write(),
        "prueba=desbordamiento" => {
            let thread = spawn("recursivo", NORMAL, || {
                black_box(recurse(0));
            });
            scheduler::join(thread.unwrap());
        }
        "prueba=interbloqueo" => {
            let lock = crate::sync::SpinLock::new(());
            let _first = lock.lock();
            let _second = lock.lock();
        }
        _ => panic!("orden desconocida: {command}"),
    }
}

pub type Test = (&'static str, fn());

// Independent groups: each one is tested in a different machine, at the same time.
const KERNEL: [Test; 27] = [
    ("excepciones", exceptions),
    ("marcos", physical_frames),
    ("paginación", page_tables),
    ("montón", heap_allocations),
    ("montón: huecos", heap_reuse),
    ("números al azar", random_numbers),
    ("reloj", clock),
    ("espera", sleep),
    ("expropiación", || on_first_processor(preemption)),
    ("prioridades", || on_first_processor(priorities)),
    ("exclusión mutua", mutual_exclusion),
    ("fin de hilos", thread_cleanup),
    ("interrupciones por mensaje", interrupts_by_message),
    ("IPv6", crate::net::tests::long_addresses),
    ("DHCPv6", crate::net::tests::long_dhcp),
    ("red elegida", crate::net::tests::chosen),
    ("rutas", crate::net::tests::routes),
    ("dos tarjetas", crate::net::tests::two_cards),
    ("tarjetas con cable", crate::net::tests::cables),
    ("turno de otra tarjeta", crate::net::tests::turns),
    ("páginas de códigos", crate::console::pages::check),
    ("paquetes partidos", crate::net::tests::pieces),
    ("adaptadores USB", crate::usb::tests::adapters),
    ("quitar la tarjeta wifi", crate::wifi::tests::unplugging),
    ("firewall", crate::net::tests::firewall),
    ("red confinada", crate::net::tests::confined),
    ("cuentas", accounts),
];
const USER: [Test; 7] = [
    ("modo usuario", user_mode),
    ("registros de usuario", user_registers),
    ("cargador PE", pe_loader),
    ("direcciones al azar", scattered_addresses),
    ("PE dañados", damaged_images),
    ("PE con huecos", trimmed_image),
    ("programas", programs),
];
const DISK: [Test; 16] = [
    ("fechas", dates),
    ("carpetas del sistema", system_folders),
    ("archivos", files),
    ("nombres de archivo", file_names),
    ("fechas de carpetas", folder_dates),
    ("compartir y borrar", sharing),
    ("enlaces", links),
    ("enlaces duros", hard_links),
    ("permisos en el disco", security_in_disk),
    ("caché del disco", disk_cache),
    ("archivos de otra cuenta", files_of_others),
    ("leer mientras se corta", reading_while_cutting),
    ("disco lleno", full_disk),
    ("archivos al azar", random_files),
    ("archivos a la vez", parallel_files),
    ("programas compartidos", shared_images),
];

/// The first one after the usual user.
const OTHER: &[u8] = &[
    1, 5, 0, 0, 0, 0, 0, 5, 21, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xE9, 3, 0, 0,
];

/// What a user does with the files of another one.
fn files_of_others() {
    use crate::security::{Account, Token};
    const MINE: &str = r"\??\C:\Users\usuario\de-usuario.txt";
    const FOLDER: &str = r"\??\C:\de-otra";
    const INSIDE: &str = r"\??\C:\de-otra\dentro.txt";
    let as_one = |token: &Arc<Token>, action: &dyn Fn()| {
        crate::security::test_as(Some(token));
        action();
        crate::security::test_as(None);
    };
    let options = |access: u32, disposition: u32, options: u32| fs::OpenOptions {
        access,
        share: SHARE_ALL,
        disposition,
        options,
        attributes: 0,
    };
    let open = |path: &str, access: u32, disposition: u32, more: u32| {
        fs::open(path, &options(access, disposition, more)).map(|(opened, _)| opened)
    };
    let denied = |path: &str, access: u32, disposition: u32| {
        let opened = open(path, access, disposition, 0);
        assert_eq!(opened.err(), Some(Status::ACCESS_DENIED), "{path}");
    };
    let owner = |path: &str| {
        let opened = open(path, file::READ_CONTROL, file::OPEN, 0).unwrap();
        let data = opened.security(access::OWNER_PART).unwrap();
        access::part(&data, 0)
            .and_then(access::sid)
            .unwrap()
            .to_vec()
    };
    // A list with only that one.
    let only = |who: &[u8]| {
        let mut data = vec![1, 0];
        let control = access::SELF_RELATIVE | access::LIST_PRESENT | access::PROTECTED;
        data.extend(control.to_le_bytes());
        data.extend([0, 0, 0, 20].iter().flat_map(|at: &u32| at.to_le_bytes()));
        let size = access::RULE as u16 + who.len() as u16;
        let list = [2, access::LIST as u16 + size, 1, 0];
        data.extend(list.iter().flat_map(|part: &u16| part.to_le_bytes()));
        data.extend([access::ALLOW, access::FILES | access::FOLDERS]);
        data.extend(size.to_le_bytes());
        data.extend(access::ALL.to_le_bytes());
        data.extend(who);
        data
    };
    let usual = Token::new(integrity::MEDIUM);
    let other = Token::of(
        Account::new(OTHER.to_vec(), access::USERS.to_vec(), None),
        integrity::MEDIUM,
    );
    let list = file::READ_DATA;
    as_one(&usual, &|| {
        drop(open(MINE, file::GENERIC_WRITE, file::CREATE, 0).unwrap());
    });
    assert_eq!(owner(MINE), access::USER);
    as_one(&other, &|| {
        // Neither what is of the other, nor what there is in its folder.
        denied(MINE, file::READ_DATA, file::OPEN);
        denied(MINE, file::WRITE_DATA, file::OPEN);
        denied(MINE, file::DELETE, file::OPEN);
        denied(r"\??\C:\Users\usuario", list, file::OPEN);
        denied(r"\??\C:\Temp", list, file::OPEN);
        denied(
            r"\??\C:\Users\usuario\nuevo.txt",
            file::WRITE_DATA,
            file::CREATE,
        );
        denied(r"\??\C:\Windows\nuevo.txt", file::WRITE_DATA, file::CREATE);
        denied(
            r"\??\C:\Users\Default\nuevo.txt",
            file::WRITE_DATA,
            file::CREATE,
        );
        drop(open(r"\??\C:\Windows", list, file::OPEN, 0).unwrap());
        // What it creates is its own, and it can decide who uses it.
        let access = file::GENERIC_WRITE | file::WRITE_DAC;
        let folder = open(FOLDER, access, file::CREATE, file::DIRECTORY_FILE).unwrap();
        drop(open(INSIDE, file::GENERIC_WRITE, file::CREATE, 0).unwrap());
        folder
            .set_security(access::LIST_PART, &only(OTHER))
            .unwrap();
        drop(open(INSIDE, file::READ_DATA | file::WRITE_DATA, file::OPEN, 0).unwrap());
    });
    assert!(owner(FOLDER) == OTHER && owner(INSIDE) == OTHER);
    as_one(&usual, &|| {
        denied(INSIDE, file::READ_DATA, file::OPEN);
        denied(INSIDE, file::READ_CONTROL, file::OPEN);
        denied(FOLDER, list, file::OPEN);
        denied(r"\??\C:\de-otra\mio.txt", file::WRITE_DATA, file::CREATE);
    });
    // The system goes everywhere, and leaves nothing behind.
    let delete = |path: &str, more: u32| {
        let more = more | file::DELETE_ON_CLOSE;
        drop(open(path, file::DELETE, file::OPEN, more).unwrap());
    };
    delete(INSIDE, 0);
    delete(FOLDER, file::DIRECTORY_FILE);
    delete(MINE, 0);
}

/// Whose things are, and who can use them. What programs do with this is tested by `accounts`.
fn accounts() {
    use crate::security::{Account, Token, Who};
    let other = Account::new(OTHER.to_vec(), access::USERS.to_vec(), None);
    let (own, administrator) = (Token::new(integrity::MEDIUM), Token::new(integrity::HIGH));
    // Without being an administrator there is no high level, whatever is asked for.
    let other = Token::of(other, integrity::HIGH);
    assert_eq!(other.level(), integrity::MEDIUM);
    assert!(own.who().is_hidden_from(&other.who()) && other.who().is_hidden_from(&own.who()));
    assert!(!other.who().is_hidden_from(&administrator.who()));
    assert!(!own.who().is_hidden_from(&administrator.who()));
    // What is of the system, or of nobody, is only a matter of levels.
    assert!(
        !Token::new(integrity::SYSTEM)
            .who()
            .is_hidden_from(&other.who())
    );
    assert!(!Who::from(integrity::MEDIUM).is_hidden_from(&other.who()));
    // The copies are of the same one, and each one that signs in has its own session.
    let copy = other.copy(integrity::LOW);
    assert!(copy.account().is_same(other.account()) && copy.logon() == other.logon());
    assert_ne!(other.logon(), own.logon());
    // What the system opens with fewer rights, like the services, does not end when someone leaves.
    let service = Token::new(integrity::SYSTEM).copy(integrity::HIGH);
    assert!(!service.ends_with_session());
    assert!(!service.linked(integrity::MEDIUM).ends_with_session());
    assert!(own.ends_with_session() && copy.ends_with_session());
    assert!(administrator.linked(integrity::MEDIUM).ends_with_session());
    // Nobody acts as another one, except for an administrator that does not do without it.
    assert!(own.may_act_as(own.account()).is_ok() && own.may_act_as(other.account()).is_err());
    assert!(other.may_act_as(own.account()).is_err());
    administrator.adjust([1 << comun::privilege::IMPERSONATE, 0, 0]);
    assert!(administrator.may_act_as(other.account()).is_ok());
    administrator.adjust([0, 0, 1 << comun::privilege::IMPERSONATE]);
    assert!(administrator.may_act_as(other.account()).is_err());
}

fn run_all(tests: &[Test]) {
    // The network is configured in the background, and what it learns stays in the heap: the tests
    // that measure the memory would count it as lost. If nobody answers, nothing more arrives.
    const PATIENCE_MS: u64 = 15_000;
    if !crate::net::wait_until_configured(scheduler::deadline(PATIENCE_MS)) {
        println!("Red: sigue sin configurar");
    }
    for (name, test) in tests {
        let start = scheduler::ticks();
        test();
        let elapsed = (scheduler::ticks() - start) * 1000 / TICKS_PER_SECOND;
        println!("[ok] {name} ({elapsed} ms)");
    }
    println!("[ok] pruebas completadas");
}

/// Free frames, counting as free those the heap has kept, and those of `C:` if it is in memory.
pub fn available_frames() -> usize {
    frames::stats().0 + heap::stats().1 / PAGE_SIZE as usize + fs::frames_of_disk()
}

/// Repeats something until it no longer uses new memory, and checks that none is lost.
pub fn without_leaks(action: impl Fn()) {
    // Depending on how the threads coincide, more or fewer page tables are needed, and they are
    // kept. The network also keeps what it learns, such as its address, which may arrive halfway.
    // What is really lost is lost in every round.
    let mut measures: Vec<(usize, usize)> = Vec::with_capacity(6);
    while measures.len() < measures.capacity() {
        action();
        // What belongs to the last threads is freed when some processor has nothing to do.
        scheduler::sleep_ms(50);
        // Forgets the finished processes. Otherwise, it is done when creating another, and how many
        // remain depends on how long they take to be freed.
        drop(crate::process::all());
        let now = (available_frames(), heap::stats().0);
        if measures.iter().any(|old| now.0 >= old.0 && now.1 <= old.1) {
            return;
        }
        measures.push(now);
    }
    panic!("se pierde memoria: {measures:?}");
}

/// Xorshift generator: it always gives the same sequence.
pub fn next_random(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

fn exceptions() {
    let before = BREAKPOINTS.load(Ordering::Relaxed);
    let (mut a, mut b) = (0x1111_u64, 0x2222_u64);
    // SAFETY: the `int3` handler returns preserving the registers.
    unsafe { asm!("int3", inout("r12") a, inout("rax") b) };
    assert_eq!((a, b), (0x1111, 0x2222));
    assert_eq!(BREAKPOINTS.load(Ordering::Relaxed), before + 1);
}

fn physical_frames() {
    let before = available_frames();
    let mut list: Vec<u64> = (0..500).map(|_| frames::allocate().unwrap()).collect();
    for &phys in &list {
        // SAFETY: the frame is ours.
        unsafe {
            assert_eq!(*phys_to_virt::<u64>(phys), 0);
            *phys_to_virt::<u64>(phys) = phys;
        }
    }
    for &phys in &list {
        // SAFETY: same as above.
        assert_eq!(unsafe { *phys_to_virt::<u64>(phys) }, phys);
    }
    list.sort_unstable();
    assert!(
        list.windows(2).all(|pair| pair[0] < pair[1]),
        "hay marcos repetidos"
    );
    // SAFETY: nobody else uses them.
    list.into_iter()
        .for_each(|phys| unsafe { frames::free(phys) });
    assert_eq!(available_frames(), before);
}

fn page_tables() {
    let root = paging::current_root();
    // The first round creates the intermediate tables, which are kept.
    for round in 0..2 {
        let before = available_frames();
        let virt = SCRATCH_BASE + 5 * PAGE_SIZE;
        assert_eq!(paging::translate(root, virt), None);
        // Two different frames in the same page: if the translation of the first one stayed in the
        // TLB, the second write would end up in it.
        for phys in [(); 2].map(|_| frames::allocate().unwrap()) {
            let expected = phys + 1;
            paging::map(root, virt, phys, paging::WRITE | paging::NO_EXECUTE).unwrap();
            assert_eq!(paging::translate(root, virt + 0x123), Some(phys + 0x123));
            // SAFETY: the page is ours.
            unsafe {
                (virt as *mut u64).write_volatile(expected);
                assert_eq!(phys_to_virt::<u64>(phys).read_volatile(), expected);
                assert_eq!(paging::unmap(root, virt), Some(phys));
                frames::free(phys);
            }
        }
        assert_eq!(paging::translate(root, virt), None);
        assert!(round == 0 || available_frames() == before);
    }
    let code = run as *const () as u64;
    let phys = paging::translate(root, code).unwrap();
    // SAFETY: it is kernel code, mapped for reading through both paths.
    unsafe { assert_eq!(*(code as *const u64), *phys_to_virt::<u64>(phys)) };
}

fn heap_allocations() {
    let before = heap::stats().0;
    {
        let numbers: Vec<u64> = (0..50_000).collect();
        assert_eq!(numbers.iter().sum::<u64>(), 1_249_975_000);

        let mut map = BTreeMap::new();
        for i in 0..500u32 {
            map.insert(i * 7919 % 500, alloc::format!("valor {i}"));
        }
        assert!(map.len() == 500 && map.keys().is_sorted());

        #[repr(align(4096))]
        struct Page([u8; 4096]);
        let pages: Vec<Box<Page>> = (0..4).map(|i| Box::new(Page([i; 4096]))).collect();
        for (i, page) in pages.iter().enumerate() {
            assert!((&raw const **page as usize).is_multiple_of(4096));
            assert!(page.0.iter().all(|&byte| byte == i as u8));
        }
        assert_eq!(String::from("ñandú").chars().count(), 5);
    }
    assert_eq!(heap::stats().0, before, "se ha perdido memoria del montón");
}

/// Allocates and frees out of order, checking that no block overwrites another.
fn heap_reuse() {
    // Freeing first the even ones and then the odd ones, each hole has to be merged with the
    // previous and the next one; otherwise, the large block does not fit.
    const LARGE: usize = 256 * 1024;
    drop(alloc::vec![0u8; LARGE]);
    let size = heap::stats().1;
    let (even, odd): (Vec<_>, Vec<_>) = (0..LARGE / 4096)
        .map(|i| (i, alloc::vec![0u8; 4096]))
        .partition(|(i, _)| i % 2 == 0);
    drop(even);
    drop(odd);
    drop(alloc::vec![0u8; LARGE]);
    assert_eq!(heap::stats().1, size, "los huecos vecinos no se juntan");

    let mut random = 0x1234_5678_9ABC_DEF0;
    let mut blocks: Vec<Option<Vec<u8>>> = (0..64).map(|_| None).collect();
    let mut size_after_warmup = 0;
    for step in 0..20_000 {
        let slot = next_random(&mut random) as usize % blocks.len();
        if let Some(block) = blocks[slot].take() {
            assert!(
                block.iter().all(|&byte| byte == slot as u8),
                "un bloque ha pisado a otro"
            );
        } else {
            let size = 1 + next_random(&mut random) as usize % 3000;
            blocks[slot] = Some(alloc::vec![slot as u8; size]);
        }
        if step == 5_000 {
            size_after_warmup = heap::stats().1;
        }
    }
    // If the holes were not merged, the heap would grow endlessly.
    assert!(
        heap::stats().1 <= size_after_warmup + 128 * 1024,
        "el montón no reutiliza huecos"
    );
}

/// Compares the ticks with the real-time clock, which is independent.
fn clock() {
    fn next_second() -> u64 {
        let read = |register| {
            // SAFETY: reading the registers of the CMOS clock has no effects.
            unsafe {
                outb(0x70, register);
                inb(0x71)
            }
        };
        let first = read(0);
        // Bit 7 of register A indicates that the time is being updated.
        while read(0x0A) & 0x80 != 0 || read(0) == first {
            core::hint::spin_loop();
        }
        scheduler::ticks()
    }
    let start = next_second();
    let elapsed = next_second() - start;
    let expected = TICKS_PER_SECOND;
    assert!(
        elapsed.abs_diff(expected) <= expected / 10,
        "{elapsed} tics en un segundo"
    );
}

fn sleep() {
    let start = scheduler::ticks();
    scheduler::sleep_ms(100);
    let elapsed = scheduler::ticks() - start;
    assert!(
        (10..=13).contains(&elapsed),
        "100 ms han durado {elapsed} tics"
    );
}

/// The numbers are given in blocks or one by one, and each one calls whoever attends it.
fn interrupts_by_message() {
    use crate::arch::messages;
    static ARRIVED: AtomicU64 = AtomicU64::new(0);
    ARRIVED.store(0, Ordering::SeqCst);
    let block = messages::reserve(8, true).expect("quedan números");
    assert!(block[0].is_multiple_of(8), "el bloque no está alineado");
    assert!(block.iter().zip(block[0]..).all(|(&one, at)| one == at));
    let loose = messages::reserve(3, false).expect("quedan números");
    assert!(loose.iter().all(|one| !block.contains(one)), "repetidos");
    assert!(messages::reserve(messages::COUNT, false).is_none());
    let number = block[5];
    messages::attend(
        number,
        Box::new(|| _ = ARRIVED.fetch_add(1, Ordering::SeqCst)),
    );
    for turn in 1..=3 {
        messages::imitate(number);
        for _ in 0..100 {
            if ARRIVED.load(Ordering::SeqCst) == turn {
                break;
            }
            scheduler::sleep_ms(1);
        }
        assert_eq!(ARRIVED.load(Ordering::SeqCst), turn, "no ha llegado");
    }
    messages::leave(number);
    // Nobody's: it is only answered.
    messages::imitate(number);
    messages::imitate(loose[0]);
    scheduler::sleep_ms(10);
    assert_eq!(ARRIVED.load(Ordering::SeqCst), 3, "ha llegado una de nadie");
    messages::free(&block);
    messages::free(&loose);
}

/// Threads that never yield the CPU: they only all advance if the timer preempts them, and they
/// only get the calculation right if their registers are preserved. Another one with higher
/// priority interrupts them on every tick, and even so they all get their turn.
fn preemption() {
    fn work(seed: u64) -> u64 {
        let mut state = seed;
        (0..200_000).fold(0, |sum: u64, _| sum.wrapping_add(next_random(&mut state)))
    }
    static STOP: AtomicBool = AtomicBool::new(false);
    static ROUNDS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

    let interrupting = spawn("interrumpe", NORMAL + 1, || {
        while !STOP.load(Ordering::Relaxed) {
            scheduler::sleep_ms(0);
        }
    });
    let threads = [0, 1, 2].map(|i| {
        let expected = work(i as u64 + 1);
        spawn("calculo", NORMAL, move || {
            while !STOP.load(Ordering::Relaxed) {
                assert_eq!(work(i as u64 + 1), expected, "registros corrompidos");
                ROUNDS[i].fetch_add(1, Ordering::Relaxed);
            }
        })
        .unwrap()
    });
    scheduler::sleep_ms(500);
    STOP.store(true, Ordering::Relaxed);
    threads.into_iter().for_each(scheduler::join);
    scheduler::join(interrupting.unwrap());
    let rounds = ROUNDS.each_ref().map(|r| r.load(Ordering::Relaxed));
    assert!(
        rounds.iter().all(|&r| r > 0),
        "algún hilo no ha corrido: {rounds:?}"
    );
}

fn priorities() {
    let order = Arc::new(Mutex::new(Vec::new()));
    let threads = [("baja", 4), ("media", 6), ("alta", 12)].map(|(name, priority)| {
        let order = order.clone();
        spawn(name, priority, move || order.lock().push(priority)).unwrap()
    });
    // The one with priority 12 has already run; the others wait for this thread to stop.
    assert_eq!(*order.lock(), [12]);
    threads.into_iter().for_each(scheduler::join);
    assert_eq!(*order.lock(), [12, 6, 4]);
}

fn mutual_exclusion() {
    let counter = Arc::new(Mutex::new(0));
    let threads = [(); 4].map(|_| {
        let counter = counter.clone();
        spawn("contador", NORMAL, move || {
            for _ in 0..250 {
                let mut value = counter.lock();
                let read = *value;
                scheduler::yield_now(); // the worst possible moment
                *value = read + 1;
            }
        })
        .unwrap()
    });
    threads.into_iter().for_each(scheduler::join);
    assert_eq!(*counter.lock(), 1000);
}

fn thread_cleanup() {
    without_leaks(|| {
        for _ in 0..200 {
            scheduler::join(spawn("efimero", NORMAL, || {}).unwrap());
        }
    });
}

fn bad_write() {
    // SAFETY: none; the page fault is intended.
    unsafe { ((SCRATCH_BASE + 0xDEAD_0000) as *mut u64).write_volatile(1) };
}

#[allow(unconditional_recursion)]
fn recurse(depth: u64) -> u64 {
    black_box(recurse(black_box(depth + 1))) + 1
}

/// Runs machine code in user mode, in a process of its own.
pub fn start_code(code: &[u8], argument: u64) -> Arc<Process> {
    let mut space = AddressSpace::new(Scatter::None).unwrap();
    let mut allocate = |protection| {
        let (base, size) = space.reserve(None, 0x4000).unwrap();
        // The first page of each area is left without memory.
        space
            .commit(base + 0x1000, size - 0x1000, protection)
            .unwrap();
        base
    };
    let code_base = allocate(memory::EXECUTE_READ) + 0x1000;
    let data = allocate(memory::READ_WRITE);
    let (_, stack_top) = space.reserve_stack(0).unwrap();
    space.initialize(code_base, code).unwrap();
    let process = Arc::new(Process::new("prueba", space));
    let entry = UserEntry {
        rip: code_base,
        rsp: stack_top - 0x28,
        rcx: argument,
        rdx: data + 0x1000,
    };
    process
        .start(entry, 0, data + 0x1000, [None; 2], false)
        .unwrap();
    process
}

fn run_code(code: &[u8], argument: u64) -> Status {
    crate::process::wait(&start_code(code, argument))
}

/// Machine code of an assembly fragment.
#[macro_export]
macro_rules! code {
    ($($line:tt)*) => {{
        #[unsafe(naked)]
        extern "C" fn fragment() {
            core::arch::naked_asm!("8:", $($line)*, "9:", ".quad 9b - 8b")
        }
        let start = fragment as *const u8;
        // After the code comes its size: the point where it matches is searched for. SAFETY: it is
        // kernel code, which can be read.
        unsafe {
            let length = (0..).find(|&n| start.add(n).cast::<u64>().read_unaligned() == n as u64);
            core::slice::from_raw_parts(start, length.unwrap())
        }
    }};
}

fn user_mode() {
    let churn = || {
        // Ends returning as its code the argument it receives.
        let exit = code!(
            "mov edx, ecx",
            "mov r10, -1",
            "xor eax, eax",
            "syscall",
            "ud2"
        );
        assert_eq!(run_code(exit, 1234), Status(1234));
        // GS points to the environment block, which is empty here.
        let gs = code!(
            "mov rdx, gs:[0x30]",
            "mov r10, -1",
            "xor eax, eax",
            "syscall",
            "ud2"
        );
        assert_eq!(run_code(gs, 0), Status(0));

        let write = code!("mov qword ptr [rcx], 1", "ud2");
        let kernel = user_mode as *const () as u64;
        for address in [0, kernel, SCRATCH_BASE, 0x5000_0000] {
            assert_eq!(run_code(write, address), Status::ACCESS_VIOLATION);
        }
        let jump = code!("jmp rcx");
        assert_eq!(run_code(jump, kernel), Status::ACCESS_VIOLATION);
        // The stack cannot be executed.
        assert_eq!(run_code(code!("jmp rsp"), 0), Status::ACCESS_VIOLATION);
        let overflow = code!("2:", "push rcx", "jmp 2b");
        assert_eq!(run_code(overflow, 0), Status::STACK_OVERFLOW);

        assert_eq!(run_code(code!("cli"), 0), Status::PRIVILEGED_INSTRUCTION);
        assert_eq!(run_code(code!("int 0x21"), 0), Status::ACCESS_VIOLATION);
        assert_eq!(run_code(code!("ud2"), 0), Status::ILLEGAL_INSTRUCTION);
        assert_eq!(run_code(code!("int3"), 0), Status::BREAKPOINT);
        assert_eq!(run_code(code!("int 0x29"), 0), Status::STACK_BUFFER_OVERRUN);
        let divide = code!("xor ecx, ecx", "div ecx");
        assert_eq!(run_code(divide, 0), Status::INTEGER_DIVIDE_BY_ZERO);

        // NtDisplayString and NtWriteFile with kernel or unmapped pointers: the call must give an
        // error, which here is returned as the exit code.
        let bad_pointer = code!(
            "mov r10, rcx",
            "mov eax, 1",
            "syscall",
            "mov edx, eax",
            "mov r10, -1",
            "xor eax, eax",
            "syscall",
            "ud2"
        );
        for address in [0, kernel, SCRATCH_BASE, u64::MAX - 4, 0x5000_0000] {
            assert_eq!(run_code(bad_pointer, address), Status::ACCESS_VIOLATION);
        }
        let bad_number = code!(
            "mov eax, 0xFFFF",
            "syscall",
            "mov edx, eax",
            "mov r10, -1",
            "xor eax, eax",
            "syscall",
            "ud2"
        );
        assert_eq!(run_code(bad_number, 0), Status::INVALID_SYSTEM_SERVICE);
    };
    // The process list grows if several wait at once to be reaped, and it no longer shrinks. Let
    // that happen before measuring.
    let exit = code!(
        "mov edx, ecx",
        "mov r10, -1",
        "xor eax, eax",
        "syscall",
        "ud2"
    );
    let many: Vec<_> = (0..16).map(|_| start_code(exit, 0)).collect();
    for process in &many {
        crate::process::wait(process);
    }
    drop(many);
    without_leaks(churn);
}

/// Several processes in a loop, each with a value in a general register and in an SSE one: if the
/// context switch mixes them up, they end with another code.
fn user_registers() {
    let spin = code!(
        "mov r12, rcx",
        "movq xmm7, rcx",
        "mov r13d, 60000000",
        "2:",
        "movq rax, xmm7",
        "cmp rax, r12",
        "jne 4f",
        "dec r13d",
        "jnz 2b",
        "4:",
        "movq rdx, xmm7",
        "mov r10, -1",
        "xor eax, eax",
        "syscall",
        "ud2"
    );
    // Enough of them for every processor to have several.
    let running: Vec<_> = (0..3 * processor::count() as u64)
        .map(|index| 11 * (index + 1))
        .map(|value| (value, start_code(spin, value)))
        .collect();
    let start = scheduler::ticks();
    for (value, process) in running {
        assert_eq!(crate::process::wait(&process), Status(value as u32));
    }
    let elapsed = scheduler::ticks() - start;
    assert!(
        elapsed > 3,
        "han acabado sin llegar a turnarse: {elapsed} tics"
    );
}

fn module(name: &str) -> &'static [u8] {
    let mut modules = limine::modules();
    modules
        .find(|(path, _)| path.ends_with(name))
        .expect("falta un módulo")
        .1
}

/// Loads a program that uses no DLL and waits for it to end.
fn run_image(file: &[u8], occupy_its_place: bool) -> Status {
    let mut space = AddressSpace::new(Scatter::None).unwrap();
    let image = Image::parse(file).unwrap();
    if occupy_its_place {
        space.reserve(Some(image.base()), 1).unwrap();
    }
    let mapped = image.map(&mut space).unwrap();
    assert_eq!(mapped.relocated, occupy_its_place);
    let (_, stack_top) = space.reserve_stack(0).unwrap();
    let process = Arc::new(Process::new("minimo.exe", space));
    let entry = UserEntry {
        rip: mapped.entry,
        rsp: stack_top - 0x28,
        rcx: 0,
        rdx: 0,
    };
    process.start(entry, 0, 0, [None; 2], false).unwrap();
    crate::process::wait(&process)
}

fn pe_loader() {
    let file = module("minimo.exe");
    assert_eq!(run_image(file, false), Status(42));
    assert_eq!(run_image(file, true), Status(42));
}

/// Nothing is where it was the last time, and nothing steps on anything else.
fn scattered_addresses() {
    const COUNT: usize = 64;
    let file = module("minimo.exe");
    let images: Vec<_> = (0..COUNT).map(|_| Image::parse(file).unwrap()).collect();
    let mut bases: Vec<u64> = images.iter().map(|image| image.base()).collect();
    bases.sort_unstable();
    assert!(bases.iter().all(|&base| base >= 0x7FF0_0000_0000));
    assert!(bases.windows(2).all(|pair| pair[1] - pair[0] >= 0x1_0000));
    let spread = bases[COUNT - 1] - bases[0];
    assert!(spread > 0x4_0000_0000, "todas en {spread:#x}");

    let place = |scatter| {
        let mut space = AddressSpace::new(scatter).unwrap();
        let first = space.reserve(None, 0x1000).unwrap().0;
        assert_eq!(space.reserve(None, 0x1000).unwrap().0, first + 0x1_0000);
        (first, space.reserve_stack(0).unwrap().0)
    };
    // A program that does not say it can cope with it finds everything as always.
    assert_eq!(place(Scatter::None), (0x1_0000, 0x3_0000));
    assert!(place(Scatter::Low).1 < 0x200_0000);
    let mut places: Vec<u64> = (0..COUNT)
        .flat_map(|_| <[u64; 2]>::from(place(Scatter::Wide)))
        .collect();
    assert!(places.iter().all(|&at| at >> 40 == 1));
    places.sort_unstable();
    places.dedup();
    // Of 128 among 16 million, two may coincide, but not many.
    assert!(places.len() > 2 * COUNT - 4, "{}", places.len());
}

/// What is used when the CPU gives no random numbers, against the example in section 2.3.2 of
/// RFC 8439, and that what it gives changes.
fn random_numbers() {
    let key =
        core::array::from_fn(|i| u64::from_le_bytes(core::array::from_fn(|j| (i * 8 + j) as u8)));
    let block = random::block(&key, [1, 0x0900_0000, 0x4A00_0000, 0]);
    let start = [
        0x10, 0xF1, 0xE7, 0xE4, 0xD1, 0x3B, 0x59, 0x15, 0x50, 0x0F, 0xDD, 0x1F, 0xA3, 0x20, 0x71,
        0xC4,
    ];
    let end = [
        0xB5, 0x12, 0x9C, 0xD1, 0xDE, 0x16, 0x4E, 0xB9, 0xCB, 0xD0, 0x83, 0xE8, 0xA2, 0x50, 0x3C,
        0x4E,
    ];
    assert_eq!((&block[..16], &block[48..]), (&start[..], &end[..]));

    let mut bytes = alloc::vec![0; 64 << 10];
    random::software(&mut bytes);
    let mut counts = [0_u32; 256];
    bytes.iter().for_each(|&byte| counts[byte as usize] += 1);
    // On average 256; the deviation is 16.
    assert!(counts.iter().all(|count| (128..384).contains(count)));
    let mut again = [[0; 32]; 2];
    again.iter_mut().for_each(|bytes| random::software(bytes));
    assert_ne!(again[0], again[1]);
}

/// Changes bytes at random: the loader may accept or reject the file, but it must never fail itself
/// or lose memory.
fn damaged_images() {
    let original = module("minimo.exe");
    for length in (0..original.len()).step_by(7) {
        // When cut, only the final padding may be missing, so it does not always fail.
        let _ = Image::parse(&original[..length]);
    }
    let mut random = 0xFEED_BEEF;
    let mut accepted = 0;
    // Meanwhile, others may ask for memory and keep it, such as the network with its address. What
    // was lost here would be lost in each stretch.
    let mut stretches = Vec::new();
    for round in 0..3000 {
        let mut file = original.to_vec();
        for _ in 0..1 + next_random(&mut random) % 4 {
            // Half of the time, in the headers, which are the delicate part.
            let limit = if next_random(&mut random) % 2 == 0 {
                0x300
            } else {
                file.len()
            };
            let at = next_random(&mut random) as usize % limit;
            file[at] = next_random(&mut random) as u8;
        }
        if let Ok(image) = Image::parse(&file) {
            let mut space = AddressSpace::new(Scatter::None).unwrap();
            space.reserve(Some(image.base()), 1).unwrap();
            if let Ok(mapped) = image.map(&mut space) {
                accepted += 1;
                // What it contains is not read until someone looks at it. It may say that it is
                // huge, and looking at everything would use up the memory.
                let looked = mapped.size.min(64 << 20);
                for page in (mapped.base..mapped.base + looked).step_by(0x1000) {
                    let _ = space.read(page, &mut [0]);
                }
            }
        }
        drop(file);
        if round % 500 == 499 {
            stretches.push((available_frames(), heap::stats().0));
        }
    }
    assert!((100..3000).contains(&accepted), "{accepted} aceptados");
    let is_kept = stretches.windows(2).any(|pair| pair[0] == pair[1]);
    assert!(is_kept, "se pierde memoria: {stretches:?}");
}

/// A program that takes up much more than its file, as those that leave out what they do not use.
fn trimmed_image() {
    const SIZE: u32 = 512 << 20;
    let mut file = module("minimo.exe").to_vec();
    let header = u32::from_le_bytes(file[0x3C..0x40].try_into().unwrap()) as usize;
    let size_at = header + 24 + 56;
    file[size_at..size_at + 4].copy_from_slice(&SIZE.to_le_bytes());
    let before = available_frames();
    assert_eq!(run_image(&file, false), Status(42));
    let image = Image::parse(&file).unwrap();
    let mut space = AddressSpace::new(Scatter::None).unwrap();
    let mapped = image.map(&mut space).unwrap();
    assert_eq!(mapped.size, SIZE as u64);
    let mut last = [1];
    space
        .read(mapped.base + mapped.size - 1, &mut last)
        .unwrap();
    assert_eq!(last, [0]);
    // Its tables and little else.
    assert!(before - available_frames() < (8 << 20) / PAGE_SIZE as usize);
}

/// Runs `hola.exe` after changing one of the names it contains.
fn run_patched(from: &str, to: &str) -> Status {
    let mut data = module(r"\hola.exe").to_vec();
    // Depending on the build, the names of the DLLs are in capital letters.
    let is_it = |found: &[u8]| found.eq_ignore_ascii_case(from.as_bytes());
    let at = data.windows(from.len()).position(is_it);
    data[at.unwrap()..][..to.len()].copy_from_slice(to.as_bytes());
    create("roto.exe").write(Some(0), &data).unwrap();
    let status = crate::process::run(r"C:\roto.exe", "", false, integrity::HIGH);
    delete("roto.exe").unwrap();
    status.unwrap()
}

fn programs() {
    let run = |path, arguments| crate::process::run(path, arguments, false, integrity::HIGH);
    let round = || {
        assert_eq!(run("C:\\Pruebas\\hola-nt.exe", ""), Ok(Status(5)));
        assert_eq!(run("C:\\Pruebas\\minimo.exe", ""), Ok(Status(42)));
        assert_eq!(run("C:\\Pruebas\\hola.exe", ""), Ok(Status(0)));
        assert_eq!(run("C:\\Pruebas\\pruebas.exe", "abc"), Ok(Status(103)));
        assert_eq!(run("C:\\Pruebas\\hilos.exe", ""), Ok(Status(0xE123_4567)));
        assert_eq!(run("C:\\Pruebas\\procesos.exe", ""), Ok(Status(0)));
        assert_eq!(run("C:\\Pruebas\\compartida.exe", ""), Ok(Status(0)));
        assert_eq!(
            run("C:\\Pruebas\\nada.exe", ""),
            Err(Status::OBJECT_NAME_NOT_FOUND)
        );
        for (from, to, expected) in [
            ("ExitProcess", "ExitProcesx", Status::ENTRYPOINT_NOT_FOUND),
            ("kernel32.dll\0", "kernel99", Status::DLL_NOT_FOUND),
        ] {
            assert_eq!(run_patched(from, to), expected);
        }
        // What is still to be saved to disk also takes memory.
        fs::flush().unwrap();
    };
    without_leaks(round);
}

fn dates() {
    let date = |year, month, day, hour, minute, second| Date {
        year,
        month,
        day,
        hour,
        minute,
        second,
    };
    assert_eq!(date(1601, 1, 1, 0, 0, 0).to_units(), 0);
    assert_eq!(
        date(1970, 1, 1, 0, 0, 0).to_units(),
        116_444_736_000_000_000
    );
    assert_eq!(
        date(2000, 3, 1, 12, 30, 15).to_units(),
        125_963_874_150_000_000
    );
    let mut random = 77;
    let mut previous = date(1601, 1, 1, 0, 0, 0);
    for day in 0..200_000 {
        let units = (day * 86_400 + (next_random(&mut random) % 86_400) as i64) * 10_000_000;
        let current = Date::from_units(units);
        assert_eq!(current.to_units(), units);
        let next_day = (current.year, current.month, current.day)
            > (previous.year, previous.month, previous.day);
        assert!(next_day || day == 0, "{previous:?} {current:?}");
        previous = current;
    }
    let now = Date::from_units(time::now());
    assert!((2024..2100).contains(&now.year), "{now:?}");
    let start = time::uptime();
    let mut last = start;
    for _ in 0..20_000 {
        let now = time::uptime();
        assert!(now >= last);
        last = now;
    }
    // Much finer than a tick, which is 100 000 units.
    scheduler::sleep_ms(50);
    assert!((500_000..5_000_000).contains(&(time::uptime() - last)));

    let second = time::UNITS_PER_SECOND;
    let mut follower = Follower::new(50 * second);
    // Nothing, very little, and a delay that is being made up for.
    for offset in [500, 509, 509, 530, 524, 518, 509, 501] {
        assert_eq!(follower.follow(offset * second / 10), None);
    }
    // The computer has slept for a minute: it is moved when the difference is still, and only once.
    let steps = [(110, None), (110, Some(60)), (110, None)];
    // And its clock has been set back.
    for (offset, moved) in steps.into_iter().chain([(80, None), (80, Some(-30))]) {
        let expected = moved.map(|seconds| seconds * second);
        assert_eq!(follower.follow(offset * second), expected);
    }
}

const READ_WRITE: u32 = file::GENERIC_READ | file::GENERIC_WRITE;
const SHARE_ALL: u32 = file::SHARE_READ | file::SHARE_WRITE | file::SHARE_DELETE;

fn open(
    name: &str,
    access: u32,
    share: u32,
    disposition: u32,
    options: u32,
) -> Result<OpenFile, Status> {
    let path = alloc::format!(r"\??\C:\{name}");
    let options = OpenOptions {
        access,
        share,
        disposition,
        options,
        attributes: 0,
    };
    fs::open(&path, &options).map(|(opened, _)| opened)
}

fn create(name: &str) -> OpenFile {
    open(name, READ_WRITE, SHARE_ALL, file::OVERWRITE_IF, 0).unwrap()
}

fn delete(name: &str) -> Result<(), Status> {
    open(name, file::DELETE, SHARE_ALL, file::OPEN, 0)?.set_delete(true)
}

fn pattern(length: usize, seed: u64) -> Vec<u8> {
    let mut random = seed;
    (0..length)
        .map(|_| next_random(&mut random) as u8)
        .collect()
}

/// Makes room in the root folder, and in the table of files of NTFS: they grow when they fill up and
/// never shrink again, and that would look like lost space.
/// The free clusters, once the thread that saves the permissions of each file has nothing left to do:
/// what it writes meanwhile would look like lost space.
fn free_clusters() -> u32 {
    fs::save_permissions().unwrap();
    fs::free_clusters().unwrap()
}

fn grow_root() {
    let names = (0..300).map(|index| alloc::format!("relleno{index}.bin"));
    names.clone().for_each(|name| drop(create(&name)));
    names.for_each(|name| delete(&name).unwrap());
}

/// The ones that are always there, and what is done with the disks of other versions.
fn system_folders() {
    let root = || fs::names(r"C:\").unwrap();
    for name in ["Program Files", "Temp", "Users", "Windows"] {
        assert!(root().iter().any(|n| n == name), "falta C:\\{name}");
    }
    assert!(root().iter().all(|name| !name.ends_with(".exe")));
    assert!(fs::names(r"C:\Users\usuario").is_ok());

    let folder = |name: &str| {
        let options = file::DIRECTORY_FILE;
        drop(open(name, READ_WRITE, SHARE_ALL, file::OPEN_IF, options).unwrap());
    };
    let put = |name: &str| {
        create(name).write(Some(0), b"viejo").unwrap();
    };
    let has = |name: &str| fs::read_file(&alloc::format!(r"C:\{name}")).is_ok();

    // What an ISO no longer brings goes away, with the folders that are left empty.
    folder("antes");
    folder(r"antes\solo");
    for name in ["suyo.txt", r"antes\sigue.txt", r"antes\solo\sobra.txt"] {
        put(name);
    }
    let old = "C:\\Antes\\SIGUE.txt\r\nC:\\antes\\solo\\sobra.txt\nC:\\no\\existe.txt\n";
    setup::sweep(old, &[r"C:\antes\sigue.txt"]);
    assert!(has("suyo.txt") && has(r"antes\sigue.txt"));
    assert_eq!(fs::names(r"C:\antes").unwrap(), [".", "..", "sigue.txt"]);

    // A folder that moves leaves a link, and it can be done again.
    for _ in 0..2 {
        setup::move_folder(r"C:\antes", r"C:\nuevo sitio\ahora").unwrap();
        assert!(has(r"antes\sigue.txt") && has(r"nuevo sitio\ahora\sigue.txt"));
    }
    let itself = file::DIRECTORY_FILE | file::OPEN_REPARSE_POINT;
    let access = READ_WRITE | file::DELETE;
    let link = open("antes", access, SHARE_ALL, file::OPEN, itself).unwrap();
    assert!(link.link_data().is_ok());
    drop(link);
    // If it was cut off before the link.
    drop(
        open(
            "antes",
            access,
            SHARE_ALL,
            file::OPEN,
            itself | file::DELETE_ON_CLOSE,
        )
        .unwrap(),
    );
    assert!(!has(r"antes\sigue.txt") && has(r"nuevo sitio\ahora\sigue.txt"));
    setup::move_folder(r"C:\antes", r"C:\nuevo sitio\ahora").unwrap();
    assert!(has(r"antes\sigue.txt"));
    // With one in each place they are joined, except for what is in both.
    folder("otra");
    put(r"otra\mia.txt");
    put(r"otra\sigue.txt");
    let join = || setup::move_folder(r"C:\otra", r"C:\nuevo sitio\ahora");
    assert_eq!(join(), Err(Status::DIRECTORY_NOT_EMPTY));
    assert!(has(r"otra\sigue.txt") && !has(r"otra\mia.txt"));
    assert!(has(r"nuevo sitio\ahora\mia.txt") && has(r"nuevo sitio\ahora\sigue.txt"));
    delete(r"otra\sigue.txt").unwrap();
    join().unwrap();
    assert!(has(r"otra\mia.txt") && has(r"otra\sigue.txt"));
    // If the new place was a link to the old one, they change places.
    setup::move_folder(r"C:\nuevo sitio\ahora", r"C:\otra").unwrap();
    assert!(has(r"otra\mia.txt") && has(r"nuevo sitio\ahora\mia.txt"));
    setup::move_folder(r"C:\otra", r"C:\nuevo sitio\ahora").unwrap();
    assert!(has(r"otra\mia.txt") && has(r"nuevo sitio\ahora\mia.txt"));
    // And without the old one there is nothing to do.
    setup::move_folder(r"C:\nada", r"C:\tampoco").unwrap();
    assert!(root().iter().all(|name| name != "nada"));

    for name in ["antes", "otra"] {
        let options = itself | file::DELETE_ON_CLOSE;
        drop(open(name, access, SHARE_ALL, file::OPEN, options).unwrap());
    }
    setup::sweep(
        "C:\\suyo.txt\nC:\\nuevo sitio\\ahora\\mia.txt\nC:\\nuevo sitio\\ahora\\sigue.txt",
        &[],
    );
    assert!(root().iter().all(|name| name != "nuevo sitio"));

    // The first time it is put; afterwards, only if it is newer and has not been removed.
    let wanted = setup::is_wanted;
    assert!(wanted("v1.2.0", None, None));
    assert!(!wanted("v1.2.0", Some("v1.2.0"), None));
    assert!(!wanted("v1.3.0", Some("v1.2.0"), None));
    assert!(wanted("v1.10.0", Some("v1.2.0"), Some("v1.9.5")));
    assert!(!wanted("v1.3.0", Some("v1.2.0"), Some("v1.3")));
    assert!(!wanted("v1.2.0", None, Some("v1.4.0")));
    let present = Some("0.1.0-preview.22-mios.1");
    assert!(wanted("0.1.0-preview.22-mios.2", None, present));
    assert!(!wanted("0.1.0-preview.9-mios.4", None, present));
}

fn files() {
    grow_root();
    let free = free_clusters();
    let data = pattern(200_000, 9);
    let opened = create("datos.bin");
    // Chunks that do not line up with the sectors.
    let mut at = 0;
    for size in [1, 510, 512, 513, 1023, 70_000].into_iter().cycle() {
        let end = data.len().min(at + size);
        opened.write(Some(at as u64), &data[at..end]).unwrap();
        at = end;
        if at == data.len() {
            break;
        }
    }
    assert_eq!(opened.entry().unwrap().size, 200_000);
    for (offset, length) in [(0, 200_000), (1, 5), (511, 2), (512, 512), (1000, 65_537)] {
        let mut read = alloc::vec![0; length];
        assert_eq!(opened.read(offset as u64, &mut read), Ok(length));
        assert!(read == data[offset..offset + length]);
    }
    let mut end = [0; 10];
    assert_eq!(opened.read(199_995, &mut end), Ok(5));
    assert_eq!(opened.read(200_000, &mut end), Ok(0));

    // Writing past the end leaves zeros in between, even if there was data there.
    opened.set_size(1000).unwrap();
    opened.write(Some(5000), b"fin").unwrap();
    let mut read = alloc::vec![1; 6000];
    assert_eq!(opened.read(0, &mut read), Ok(5003));
    assert!(read[..1000] == data[..1000]);
    assert!(read[1000..5000].iter().all(|&b| b == 0));
    assert_eq!(&read[5000..5003], b"fin");
    assert_eq!(opened.write(None, b"al"), Ok(5003));
    drop(opened);

    // Everything is still there after reading the disk again.
    fs::remount().unwrap();
    let read = fs::read_file(r"C:\datos.bin").unwrap();
    assert!(read[..1000] == data[..1000] && read[5000..] == *b"final");
    delete("DATOS.BIN").unwrap();
    assert_eq!(
        fs::read_file(r"C:\datos.bin"),
        Err(Status::OBJECT_NAME_NOT_FOUND)
    );
    assert_eq!(free_clusters(), free, "se pierde espacio");
}

/// What is read again does not go to the disk, what is written is seen at once, and the memory of the
/// cache is there for whoever asks for it.
fn disk_cache() {
    const SIZE: usize = 1 << 20;
    const CHUNK: usize = 4096;
    let reads = || fs::disk_usage().reads;
    let mut data: Vec<u8> = (0..SIZE).map(|at| (at * 31 / 7) as u8).collect();
    let options = OpenOptions {
        access: file::GENERIC_READ | file::GENERIC_WRITE | file::DELETE,
        share: 0,
        disposition: file::CREATE,
        options: 0,
        attributes: 0,
    };
    let (opened, _) = fs::open(r"\??\C:\cache.bin", &options).unwrap();
    opened.write(Some(0), &data).unwrap();
    opened.flush().unwrap();
    let read_all = |chunk: usize| {
        let mut read = alloc::vec![0; SIZE];
        for (at, part) in read.chunks_mut(chunk).enumerate() {
            assert_eq!(opened.read((at * chunk) as u64, part), Ok(part.len()));
        }
        read
    };
    fs::cache::give_back(usize::MAX);
    let before = reads();
    assert!(read_all(CHUNK) == data);
    let first = reads() - before;
    let before = reads();
    assert!(read_all(CHUNK) == data && read_all(777) == data);
    let again = reads() - before;
    println!("caché: {first} lecturas del disco, y otra vez: {again}");
    if limine::has(limine::IN_MEMORY) {
        opened.set_delete(true).unwrap();
        return;
    }
    // Reading in advance, there are many fewer than pieces.
    assert!(
        first <= (SIZE / CHUNK / 2) as u64,
        "no se lee por adelantado"
    );
    // Something else may be using the disk.
    assert!(again < 8, "no se usa la caché");

    // In the middle of a sector, and across two pages.
    for (at, length) in [(5, 3), (4000, 200), (70_000, 9000)] {
        data[at..at + length].fill(0xA5);
        opened
            .write(Some(at as u64), &data[at..at + length])
            .unwrap();
        assert!(read_all(CHUNK) == data);
    }
    // And the disk has the same.
    fs::cache::give_back(usize::MAX);
    assert!(read_all(CHUNK) == data);

    // It counts as free, and it is given to whoever asks for it.
    let (held, before) = (fs::cache::held(), frames::stats().0);
    assert!(
        held >= SIZE / PAGE_SIZE as usize,
        "solo guarda {held} páginas"
    );
    assert!(fs::cache::give_back(held / 2) >= held / 2);
    assert!(
        before.abs_diff(frames::stats().0) < 64,
        "no cuenta como libre"
    );
    opened.set_delete(true).unwrap();
}

fn file_names() {
    grow_root();
    let free = free_clusters();
    let folder = file::DIRECTORY_FILE;
    open(
        "Carpeta de prueba",
        file::READ_ATTRIBUTES,
        SHARE_ALL,
        file::CREATE,
        folder,
    )
    .unwrap();
    let mut expected: Vec<String> = [".", "..", "CORTO.TXT", "minúsculas y ñ 日本.txt", ".oculto"]
        .map(String::from)
        .into();
    // All with the same beginning, so that the short names collide.
    expected.extend((0..60).map(|i| alloc::format!("nombre bastante largo {i}.texto")));
    expected.push("x".repeat(200));
    for name in &expected[2..] {
        let opened = create(&alloc::format!(r"Carpeta de prueba\{name}"));
        opened.write(Some(0), name.as_bytes()).unwrap();
    }
    fs::remount().unwrap();
    // NTFS gives them in order and FAT32 as they were created.
    let list = |path| {
        let mut names = fs::names(path).unwrap();
        names.sort();
        names
    };
    let mut sorted = expected.clone();
    sorted.sort();
    assert_eq!(list(r"C:\Carpeta de prueba"), sorted);
    for name in &expected[2..] {
        let path = alloc::format!(r"C:\CARPETA DE PRUEBA\{}", name.to_uppercase());
        assert_eq!(fs::read_file(&path).unwrap(), name.as_bytes());
    }

    let matching = |pattern: &str| {
        let directory = open(
            "Carpeta de prueba",
            file::GENERIC_READ,
            SHARE_ALL,
            file::OPEN,
            0,
        );
        let directory = directory.unwrap();
        let mut count = 0;
        let mut result = directory.next_entry(Some(pattern), false);
        while result.is_ok() {
            count += 1;
            result = directory.next_entry(None, false);
        }
        count
    };
    let cases = [
        ("*", 66),
        ("*.TXT", 2),
        ("nombre*?.texto", 60),
        ("*largo 5?.*", 10),
        ("nada*", 0),
    ];
    for (pattern, count) in cases.into_iter().chain([("corto.txt", 1), ("*o*o*", 62)]) {
        assert_eq!(matching(pattern), count, "{pattern}");
    }

    let error = |name: &str| open(name, READ_WRITE, SHARE_ALL, file::CREATE, 0).err();
    assert_eq!(error("a?b"), Some(Status::OBJECT_NAME_INVALID));
    assert_eq!(error("punto."), Some(Status::OBJECT_NAME_INVALID));
    assert_eq!(
        error("carpeta de prueba"),
        Some(Status::OBJECT_NAME_COLLISION)
    );
    assert_eq!(error(r"no existe\a"), Some(Status::OBJECT_PATH_NOT_FOUND));
    assert_eq!(
        error(r"Carpeta de prueba\corto.txt\a"),
        Some(Status::OBJECT_PATH_NOT_FOUND)
    );
    assert_eq!(
        error(r"Carpeta de prueba\..\a"),
        Some(Status::OBJECT_NAME_INVALID)
    );

    assert_eq!(
        delete("Carpeta de prueba"),
        Err(Status::DIRECTORY_NOT_EMPTY)
    );
    for name in &expected[2..] {
        delete(&alloc::format!(r"Carpeta de prueba\{name}")).unwrap();
    }
    assert_eq!(list(r"C:\Carpeta de prueba"), [".", ".."]);
    delete("Carpeta de prueba").unwrap();
    assert_eq!(free_clusters(), free, "se pierde espacio");
}

/// Each file has in the disk the security that it has here, for other systems, and what they change
/// counts here.
fn security_in_disk() {
    if !fs::has_security() {
        return;
    }
    const FOLDER: &str = "Con permisos";
    let check = || assert_eq!(fs::check().unwrap(), Vec::<String>::new());
    let any = |name: &str, access: u32, disposition: u32, options: u32| {
        let opened = open(name, access, SHARE_ALL, disposition, options);
        opened.unwrap_or_else(|error| panic!("{name}: {error:?}"))
    };
    let folder = |name: &str| drop(any(name, READ_WRITE, file::CREATE, file::DIRECTORY_FILE));
    let make = |name: &str| drop(any(name, READ_WRITE, file::CREATE, 0));
    let part = |name: &str| {
        let access = file::READ_CONTROL;
        any(name, access, file::OPEN, 0)
            .security(access::LIST_PART)
            .unwrap()
    };
    // Only the system, and what is inside inherits it.
    let only = |flags: u8, control: u16| {
        let mut data = vec![1, 0];
        data.extend((access::SELF_RELATIVE | access::LIST_PRESENT | control).to_le_bytes());
        data.extend([0, 0, 0, 20].iter().flat_map(|at: &u32| at.to_le_bytes()));
        let rule = [
            &[0, flags, 20, 0][..],
            &access::ALL.to_le_bytes(),
            access::SYSTEM,
        ]
        .concat();
        data.extend(
            [2, 8 + rule.len() as u16, 1, 0]
                .iter()
                .flat_map(|n| n.to_le_bytes()),
        );
        data.extend(rule);
        data
    };
    let closed = only(access::FILES | access::FOLDERS, access::PROTECTED);

    folder(FOLDER);
    folder(r"Con permisos\dentro");
    for i in 0..100 {
        make(&alloc::format!(r"Con permisos\dentro\{i}.txt"));
    }
    make("suelto.txt");
    check();
    let before = part(r"Con permisos\dentro\7.txt");
    let access = file::WRITE_DAC | file::DELETE | file::READ_CONTROL;
    let opened = any(FOLDER, access, file::OPEN, file::DIRECTORY_FILE);
    opened.set_security(access::LIST_PART, &closed).unwrap();
    // It is not known what was left to do, only that there was something.
    drop(opened);
    fs::remount().unwrap();
    check();
    let after = part(r"Con permisos\dentro\7.txt");
    assert!(before != after, "no hereda lo nuevo");

    // Those that move inherit from the other folder, and those that have several names have one.
    let moved = any(
        r"Con permisos\dentro",
        access,
        file::OPEN,
        file::DIRECTORY_FILE,
    );
    moved.rename(r"\??\C:\Fuera", false).unwrap();
    drop(moved);
    check();
    assert!(part(r"Fuera\7.txt") != after, "hereda de donde estaba");
    let linked = any("suelto.txt", READ_WRITE | file::DELETE, file::OPEN, 0);
    linked
        .add_name(r"\??\C:\Con permisos\otro.txt", false)
        .unwrap();
    drop(linked);
    check();
    delete("suelto.txt").unwrap();
    check();

    // Another system closes a file and a folder.
    fs::change_from_outside(r"\Fuera\7.txt", &{
        let mut all = any(r"Fuera\7.txt", file::READ_CONTROL, file::OPEN, 0)
            .security(access::OWNER_PART | access::GROUP_PART)
            .unwrap();
        // The list goes behind.
        let at = all.len() as u32;
        let control = access::SELF_RELATIVE | access::LIST_PRESENT | access::PROTECTED;
        all[2..4].copy_from_slice(&control.to_le_bytes());
        all[16..20].copy_from_slice(&at.to_le_bytes());
        all.extend(&only(0, 0)[20..]);
        all
    })
    .unwrap();
    let taken = part(r"Fuera\7.txt");
    assert_eq!(taken[20..], only(0, 0)[20..], "no se toma lo de otro");
    assert_eq!(part(r"Fuera\8.txt"), part(r"Fuera\9.txt"));
    check();

    for i in 0..100 {
        delete(&alloc::format!(r"Fuera\{i}.txt")).unwrap();
    }
    for name in [r"Con permisos\otro.txt", "Fuera", FOLDER] {
        delete(name).unwrap();
    }
    check();
}

/// The date of a folder changes with the names it has, and only with them.
fn folder_dates() {
    grow_root();
    let free = free_clusters();
    // Any date will do, if it is not that of today: this way there is nothing to wait for, although
    // FAT32 keeps them in steps of two seconds.
    let old = Date {
        year: 2001,
        month: 2,
        day: 3,
        hour: 4,
        minute: 5,
        second: 6,
    }
    .to_units();
    let folder = |name: &str| {
        let access = READ_WRITE | file::DELETE;
        open(name, access, SHARE_ALL, file::OPEN_IF, file::DIRECTORY_FILE).unwrap()
    };
    let date = |name: &str| folder(name).entry().unwrap().modified;
    let nt = |name: &str| alloc::format!(r"\??\C:\{name}");
    let rename = |from: &str, to: &str| {
        let access = READ_WRITE | file::DELETE;
        let opened = open(from, access, SHARE_ALL, file::OPEN, 0).unwrap();
        opened.rename(&nt(to), true).unwrap();
    };
    const ALL: [&str; 3] = ["fechas", r"fechas\dentro", "otra"];
    ALL.iter().for_each(|name| drop(folder(name)));

    // Which of them change, with all of them closed and with all of them open.
    let check = |what: &str, changed: [bool; 3], action: &dyn Fn()| {
        for is_open in [false, true] {
            let opened = ALL.map(folder);
            for folder in &opened {
                folder.set_basic(0, 0, old).unwrap();
            }
            let kept = is_open.then_some(opened);
            action();
            let now = time::now();
            for (at, name) in ALL.into_iter().enumerate() {
                let found = date(name);
                assert_eq!(found != old, changed[at], "{what}: {name}, {is_open}");
                let is_recent = (now - 60 * time::UNITS_PER_SECOND..=now).contains(&found);
                assert!(is_recent || !changed[at], "{what}: {name}: {found}");
                if let Some(opened) = &kept {
                    // Changing something else does not put the old one back.
                    opened[at].set_basic(0x22, 0, 0).unwrap();
                    assert_eq!(date(name), found, "{what}: {name}");
                }
            }
        }
    };
    let (first, both) = ([true, false, false], [true, false, true]);
    check("crear", first, &|| {
        drop(create(r"fechas\a.txt"));
        // The second time it already exists.
        delete(r"fechas\a.txt").unwrap();
        drop(create(r"fechas\a.txt"));
    });
    check("escribir", [false; 3], &|| {
        let opened = create(r"fechas\a.txt");
        opened.write(Some(0), &pattern(20_000, 3)).unwrap();
        opened.set_size(10).unwrap();
        opened.set_basic(0, 0, old).unwrap();
    });
    check("cambiar el nombre", first, &|| {
        rename(r"fechas\a.txt", r"fechas\un nombre más largo.txt");
        rename(r"fechas\un nombre más largo.txt", r"fechas\a.txt");
    });
    check("mover", both, &|| {
        rename(r"fechas\a.txt", r"otra\b.txt");
        rename(r"otra\b.txt", r"fechas\a.txt");
    });
    check("poner encima", both, &|| {
        drop(create(r"otra\b.txt"));
        rename(r"otra\b.txt", r"fechas\a.txt");
    });
    check("más abajo", [false, true, false], &|| {
        drop(create(r"fechas\dentro\c.txt"));
        delete(r"fechas\dentro\c.txt").unwrap();
    });
    check("una carpeta", first, &|| {
        drop(folder(r"fechas\más"));
        delete(r"fechas\más").unwrap();
    });
    if folder("otra").volume().unwrap().system == "NTFS" {
        check("otro nombre", [false, false, true], &|| {
            let opened = open(r"fechas\a.txt", READ_WRITE, SHARE_ALL, file::OPEN, 0).unwrap();
            opened.add_name(&nt(r"otra\d.txt"), true).unwrap();
            drop(opened);
            delete(r"otra\d.txt").unwrap();
        });
        // The root has a date too, and FAT32 has nowhere to keep it.
        let before = date("");
        scheduler::sleep_ms(1);
        drop(create("e.txt"));
        assert!(date("") > before);
        delete("e.txt").unwrap();
    }

    // A folder that moves keeps its date, and it is still found where it is now.
    folder(r"fechas\dentro").set_basic(0, 0, old).unwrap();
    drop(create(r"fechas\dentro\c.txt"));
    folder(r"fechas\dentro").set_basic(0, 0, old).unwrap();
    rename(r"fechas\dentro", r"otra\dentro");
    assert_eq!(date(r"otra\dentro"), old);
    delete(r"otra\dentro\c.txt").unwrap();
    let moved = date(r"otra\dentro");
    assert!(moved > old);
    folder("fechas").set_basic(0, 0, old).unwrap();
    delete(r"fechas\a.txt").unwrap();
    let deleted = date("fechas");
    assert!(deleted > old);
    fs::remount().unwrap();
    assert_eq!((date(r"otra\dentro"), date("fechas")), (moved, deleted));

    for name in [r"otra\dentro", "otra", "fechas"] {
        delete(name).unwrap();
    }
    assert_eq!(fs::check().unwrap(), Vec::<String>::new());
    fs::flush().unwrap();
    assert_eq!(free_clusters(), free, "se pierde espacio");
}

/// Two processes with the same executable use the same memory until one changes it, and they stay
/// the same even if the file changes.
fn shared_images() {
    const NAME: &str = "comun.exe";
    let original = module("minimo.exe");
    let before = available_frames();
    create(NAME).write(Some(0), original).unwrap();
    let open_image = || {
        let access = file::GENERIC_READ;
        let file = open(NAME, access, SHARE_ALL, file::OPEN, 0).unwrap();
        Image::open(&file).unwrap()
    };
    let start = |space: &AddressSpace, base| {
        let mut data = [0; 2];
        space.read(base, &mut data).unwrap();
        data
    };
    let mut spaces = [(); 2].map(|()| AddressSpace::new(Scatter::None).unwrap());
    let image = open_image();
    assert!(Arc::ptr_eq(&image, &open_image()));
    let [first, second] = &mut spaces;
    let base = image.map(first).unwrap().base;
    assert_eq!(image.map(second).unwrap().base, base);
    assert_eq!(first.usage().memory, 0);

    assert_eq!((start(first, base), start(second, base)), (*b"MZ", *b"MZ"));
    let used = |space: &AddressSpace| (space.usage().memory, space.usage().private);
    assert_eq!(
        (used(first), used(second)),
        ((PAGE_SIZE, 0), (PAGE_SIZE, 0))
    );
    first.initialize(base, b"XY").unwrap();
    assert_eq!((start(first, base), start(second, base)), (*b"XY", *b"MZ"));
    assert_eq!(used(first), (PAGE_SIZE, PAGE_SIZE));
    assert_eq!(used(second), (PAGE_SIZE, 0));

    // What has not been read yet is what was there before, even if it is no longer on the disk. It
    // does not matter if it is replaced by a link.
    let link = |access| {
        let itself = file::OPEN_REPARSE_POINT;
        open("atajo", access, SHARE_ALL, file::OPEN_IF, itself).unwrap()
    };
    link(READ_WRITE).set_link(&link_to(NAME)).unwrap();
    create("atajo").write(Some(0), b"otra cosa").unwrap();
    link(file::DELETE).set_delete(true).unwrap();
    let mut other = AddressSpace::new(Scatter::None).unwrap();
    let mut fresh = Image::parse(original).unwrap();
    // At the same address, to be able to compare them.
    Arc::get_mut(&mut fresh).unwrap().move_to(base);
    let mapped = fresh.map(&mut other).unwrap();
    assert_eq!(mapped.base, base);
    for page in (base..base + mapped.size).step_by(PAGE_SIZE as usize) {
        let mut data = [[0; PAGE_SIZE as usize]; 2];
        second.read(page, &mut data[0]).unwrap();
        other.read(page, &mut data[1]).unwrap();
        assert!(data[0] == data[1], "{page:#x} ha cambiado");
    }
    let file = open(NAME, file::GENERIC_READ, SHARE_ALL, file::OPEN, 0).unwrap();
    assert!(Image::open(&file).is_err());
    drop(file);
    delete(NAME).unwrap();
    drop((spaces, other, image, fresh));
    assert!(available_frames() + 8 >= before);
}

fn sharing() {
    const READ: u32 = file::GENERIC_READ;
    let try_open = |access, share| open("comun.txt", access, share, file::OPEN, 0);
    create("comun.txt").write(Some(0), b"uno").unwrap();

    let reader = try_open(READ, file::SHARE_READ).unwrap();
    assert!(try_open(READ, file::SHARE_READ).is_ok());
    assert_eq!(
        try_open(READ_WRITE, SHARE_ALL).err(),
        Some(Status::SHARING_VIOLATION)
    );
    assert_eq!(try_open(READ, 0).err(), Some(Status::SHARING_VIOLATION));
    assert!(try_open(file::READ_ATTRIBUTES, 0).is_ok());
    assert_eq!(delete("comun.txt"), Err(Status::SHARING_VIOLATION));
    assert_eq!(reader.write(Some(0), b"x"), Err(Status::ACCESS_DENIED));
    drop(reader);

    // Two opens see the same data.
    let first = try_open(READ_WRITE, SHARE_ALL).unwrap();
    let second = try_open(READ_WRITE | file::DELETE, SHARE_ALL).unwrap();
    first.write(None, b" y dos").unwrap();
    let mut text = [0; 20];
    assert_eq!(second.read(0, &mut text), Ok(9));
    assert_eq!(&text[..9], b"uno y dos");

    // It is deleted when the last one is closed, and meanwhile it cannot be opened.
    second.set_delete(true).unwrap();
    drop(second);
    assert_eq!(
        try_open(READ, SHARE_ALL).err(),
        Some(Status::DELETE_PENDING)
    );
    assert_eq!(first.read(0, &mut text), Ok(9));
    drop(first);
    assert_eq!(
        try_open(READ, SHARE_ALL).err(),
        Some(Status::OBJECT_NAME_NOT_FOUND)
    );

    let options = file::DELETE_ON_CLOSE;
    let temporary = open(
        "temporal",
        READ_WRITE | file::DELETE,
        0,
        file::CREATE,
        options,
    );
    temporary.unwrap().write(Some(0), b"hasta luego").unwrap();
    let options = |options| open("temporal", READ_WRITE, 0, file::OPEN, options).err();
    assert_eq!(options(0), Some(Status::OBJECT_NAME_NOT_FOUND));
    assert_eq!(
        options(file::DELETE_ON_CLOSE),
        Some(Status::INVALID_PARAMETER)
    );

    // Read-only.
    let opened = create("fijo.txt");
    opened.set_basic(file::ATTRIBUTE_READ_ONLY, 0, 0).unwrap();
    drop(opened);
    let error = open("fijo.txt", READ_WRITE, SHARE_ALL, file::OPEN, 0).err();
    assert_eq!(error, Some(Status::ACCESS_DENIED));
    assert_eq!(delete("fijo.txt"), Err(Status::CANNOT_DELETE));
    let attributes = open("fijo.txt", file::WRITE_ATTRIBUTES, SHARE_ALL, file::OPEN, 0);
    attributes
        .unwrap()
        .set_basic(file::ATTRIBUTE_ARCHIVE, 0, 0)
        .unwrap();
    delete("fijo.txt").unwrap();
}

/// What is stored in a link to `target`.
fn link_to(target: &str) -> Vec<u8> {
    let target: Vec<u8> = target.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let length = target.len() as u16;
    let header = [0x0C, 0xA000, length + 12, 0, 0, length, 0, 0, 0, 0];
    let header = header.iter().flat_map(|part: &u16| part.to_le_bytes());
    header.chain(target).collect()
}

/// Several names for the same file, which goes away with the last one.
fn hard_links() {
    grow_root();
    let free = free_clusters();
    let nt = |name: &str| alloc::format!(r"\??\C:\{name}");
    // Letting others write, which `read_file` does not.
    let read = |name: &str| {
        let opened = open(name, file::GENERIC_READ, SHARE_ALL, file::OPEN, 0)?;
        let mut data = vec![0; opened.entry()?.size as usize];
        opened.read(0, &mut data).map(|_| data)
    };
    // The disks of versions before NTFS do not have them.
    let first = create("uno.txt");
    if first.volume().unwrap().system != "NTFS" {
        let result = first.add_name(&nt("dos.txt"), false);
        assert_eq!(result, Err(Status::NOT_SUPPORTED));
        drop(first);
        return delete("uno.txt").unwrap();
    }
    let folder = open(
        "otra",
        READ_WRITE,
        SHARE_ALL,
        file::CREATE,
        file::DIRECTORY_FILE,
    )
    .unwrap();
    assert_eq!(
        folder.add_name(&nt("mas"), false),
        Err(Status::FILE_IS_A_DIRECTORY)
    );
    drop(folder);
    first.write(Some(0), b"compartido").unwrap();
    first.add_name(&nt(r"otra\dos.txt"), false).unwrap();
    first.add_name(&nt("tres.txt"), false).unwrap();
    assert_eq!(first.names(), Ok(3));
    assert_eq!(
        first.add_name(&nt("tres.txt"), false),
        Err(Status::OBJECT_NAME_COLLISION)
    );
    assert_eq!(
        first.add_name(r"\??\D:\x", false),
        Err(Status::NOT_SAME_DEVICE)
    );

    // Through any of them it is the same, but each one knows its name.
    let access = READ_WRITE | file::DELETE;
    let second = open(r"otra\dos.txt", access, SHARE_ALL, file::OPEN, 0).unwrap();
    assert_eq!(second.path().unwrap(), r"\otra\dos.txt");
    assert_eq!(first.path().unwrap(), r"\uno.txt");
    let location = |file: &OpenFile| file.entry().unwrap().location;
    assert!(location(&first) == location(&second));
    second.write(Some(10), ", y más".as_bytes()).unwrap();
    assert_eq!(first.entry().unwrap().size, 18);
    assert_eq!(read("tres.txt").unwrap(), "compartido, y más".as_bytes());
    let who = open("uno.txt", READ_WRITE, 0, file::OPEN, 0);
    assert_eq!(who.err(), Some(Status::SHARING_VIOLATION));

    // Deleting one while the others are open only takes that name away.
    second.set_delete(true).unwrap();
    assert_eq!(first.is_delete_pending(), Ok(false));
    assert_eq!(second.is_delete_pending(), Ok(true));
    assert_eq!(read(r"otra\dos.txt").err(), Some(Status::DELETE_PENDING));
    drop(second);
    assert_eq!(
        read(r"otra\dos.txt").err(),
        Some(Status::OBJECT_NAME_NOT_FOUND)
    );
    assert_eq!(first.names(), Ok(2));
    assert_eq!(read("tres.txt").unwrap().len(), 18);

    // And the same with renaming, also on top of another name of the same file.
    let third = open("tres.txt", access, SHARE_ALL, file::OPEN, 0).unwrap();
    third.rename(&nt(r"otra\cuatro.txt"), false).unwrap();
    assert_eq!(first.path().unwrap(), r"\uno.txt");
    drop(first);
    assert_eq!(
        third.rename(&nt("uno.txt"), false),
        Err(Status::OBJECT_NAME_COLLISION)
    );
    third.rename(&nt("uno.txt"), true).unwrap();
    assert_eq!(third.names(), Ok(1));
    third.add_name(&nt("cinco.txt"), false).unwrap();
    drop(third);
    fs::remount().unwrap();
    assert_eq!(read("cinco.txt").unwrap(), read("uno.txt").unwrap());
    assert_eq!(fs::check().unwrap(), Vec::<String>::new());
    for name in ["uno.txt", "cinco.txt", "otra"] {
        delete(name).unwrap();
    }
    fs::flush().unwrap();
    assert_eq!(fs::check().unwrap(), Vec::<String>::new());
    assert_eq!(free_clusters(), free, "se pierde espacio");
}

fn links() {
    grow_root();
    let free = free_clusters();
    let itself = file::OPEN_REPARSE_POINT;
    let make = |name: &str, target: &str| {
        let opened = open(name, READ_WRITE, SHARE_ALL, file::CREATE, itself).unwrap();
        opened.set_link(&link_to(target)).unwrap();
    };
    let read = |name: &str| fs::read_file(&alloc::format!(r"C:\{name}"));
    let options = file::DIRECTORY_FILE;
    drop(open("sitio", READ_WRITE, SHARE_ALL, file::CREATE, options).unwrap());
    create(r"sitio\real.txt")
        .write(Some(0), b"contenido")
        .unwrap();

    make("entero", r"\??\C:\sitio\real.txt");
    make(r"sitio\vecino", "real.txt");
    make(r"sitio\arriba", r"..\sitio\.\vecino");
    make("raiz", r"\sitio\real.txt");
    make("carpeta", "sitio");
    for name in [
        "entero",
        r"sitio\vecino",
        r"sitio\arriba",
        "raiz",
        r"carpeta\real.txt",
    ] {
        assert_eq!(read(name).unwrap(), b"contenido", "{name}");
    }
    let opened = open("entero", READ_WRITE, SHARE_ALL, file::OPEN, 0).unwrap();
    assert_eq!(opened.path().unwrap(), r"\sitio\real.txt");
    drop(opened);

    // When it is opened itself, the other's content is neither read nor written.
    let access = READ_WRITE | file::DELETE;
    let opened = open("entero", access, SHARE_ALL, file::OPEN, itself).unwrap();
    assert_eq!(opened.path().unwrap(), r"\entero");
    assert_eq!(opened.entry().unwrap().length(), 0);
    assert_eq!(
        opened.link_data().unwrap(),
        link_to(r"\??\C:\sitio\real.txt")
    );
    assert_eq!(opened.read(0, &mut [0; 4]), Ok(0));
    assert_eq!(opened.write(None, b"x"), Err(Status::INVALID_PARAMETER));
    // Changing the attributes does not turn it into a file.
    opened.set_basic(file::ATTRIBUTE_NORMAL, 0, 0).unwrap();
    opened.rename(r"\??\C:\otro", false).unwrap();
    drop(opened);
    fs::remount().unwrap();
    assert_eq!(read("otro").unwrap(), b"contenido");
    assert_eq!(read("entero"), Err(Status::OBJECT_NAME_NOT_FOUND));

    // Writing through the link creates what it leads to.
    make("futuro", r"sitio\nuevo.txt");
    assert_eq!(read("futuro"), Err(Status::OBJECT_NAME_NOT_FOUND));
    create("futuro").write(Some(0), b"ya").unwrap();
    assert_eq!(read(r"sitio\nuevo.txt").unwrap(), b"ya");

    make("bucle", "bucle");
    assert_eq!(read("bucle"), Err(Status::REPARSE_POINT_NOT_RESOLVED));
    let plain = open(
        "sitio\\nuevo.txt",
        READ_WRITE,
        SHARE_ALL,
        file::OPEN,
        itself,
    )
    .unwrap();
    assert_eq!(plain.link_data(), Err(Status::NOT_A_REPARSE_POINT));
    assert_eq!(plain.set_link(&link_to("x")), Err(Status::NOT_SUPPORTED));
    drop(plain);
    let empty = create("vacio");
    let good = link_to("abc");
    for bad in [&good[..10], &good[..good.len() - 1], &link_to(""), &[0; 30]] {
        assert_eq!(empty.set_link(bad), Err(Status::REPARSE_DATA_INVALID));
    }
    drop(empty);

    // To a folder: programs see it as such, and deleting the link does not touch what is inside.
    let as_folder = itself | file::DIRECTORY_FILE;
    let folder = open("puente", access, SHARE_ALL, file::CREATE, as_folder).unwrap();
    folder.set_link(&link_to("sitio")).unwrap();
    let entry = folder.entry().unwrap();
    assert!(entry.is_folder() && entry.is_link() && !entry.is_directory());
    drop(folder);
    fs::remount().unwrap();
    assert_eq!(read(r"puente\real.txt").unwrap(), b"contenido");
    let seen = open(
        "puente",
        READ_WRITE,
        SHARE_ALL,
        file::OPEN,
        file::DIRECTORY_FILE,
    )
    .unwrap();
    assert_eq!(seen.path().unwrap(), r"\sitio");
    drop(seen);
    let as_file = itself | file::NON_DIRECTORY_FILE;
    let wrong = open("puente", access, SHARE_ALL, file::OPEN, as_file).map(drop);
    assert_eq!(wrong, Err(Status::FILE_IS_A_DIRECTORY));
    let full = open("sitio", access, SHARE_ALL, file::OPEN, as_folder).unwrap();
    let not_empty = full.set_link(&link_to("x"));
    assert_eq!(not_empty, Err(Status::DIRECTORY_NOT_EMPTY));
    drop(full);

    let remove = |name: &str| {
        let opened = open(name, file::DELETE, SHARE_ALL, file::OPEN, itself).unwrap();
        opened.set_delete(true).unwrap();
    };
    for name in [
        "puente", "otro", "raiz", "carpeta", "futuro", "bucle", "vacio",
    ] {
        remove(name);
    }
    assert_eq!(read(r"sitio\real.txt").unwrap(), b"contenido");
    for name in ["real.txt", "nuevo.txt", "vecino", "arriba"] {
        remove(&alloc::format!(r"sitio\{name}"));
    }
    remove("sitio");
    fs::flush().unwrap();
    assert_eq!(free_clusters(), free, "se pierde espacio");
    assert!(fs::check().unwrap().is_empty());
}

/// Several read a file at once while it is cut, and what was its place goes to another one: they
/// must never see what that one has.
fn reading_while_cutting() {
    const READERS: usize = 4;
    const SIZE: usize = 512 << 10;
    const ROUNDS: usize = 40;
    const OWN: u8 = 0xA1;
    const FOREIGN: u8 = 0xB2;
    static GO_ON: AtomicBool = AtomicBool::new(true);
    static READS: AtomicU64 = AtomicU64::new(0);
    static STRANGE: AtomicU64 = AtomicU64::new(0);
    for counter in [&READS, &STRANGE] {
        counter.store(0, Ordering::Relaxed);
    }
    GO_ON.store(true, Ordering::Relaxed);
    let cut = Arc::new(create("cortado.bin"));
    let own = vec![OWN; SIZE];
    cut.write(Some(0), &own).unwrap();
    let start = |seed: usize| {
        let cut = cut.clone();
        let read = move || {
            let mut random = seed as u64 + 1;
            let mut buffer = vec![0; 70_000];
            while GO_ON.load(Ordering::Relaxed) {
                let offset = next_random(&mut random) % SIZE as u64;
                let length = next_random(&mut random) as usize % buffer.len();
                let count = cut.read(offset, &mut buffer[..length]).unwrap();
                READS.fetch_add(1, Ordering::Relaxed);
                // What it grows is zeros.
                let is_strange = |byte: &u8| ![0, OWN].contains(byte);
                let strange = buffer[..count].iter().filter(|byte| is_strange(byte));
                STRANGE.fetch_add(strange.count() as u64, Ordering::Relaxed);
            }
        };
        scheduler::spawn("lector", scheduler::NORMAL, read).unwrap()
    };
    let readers: Vec<_> = (0..READERS).map(start).collect();
    let foreign = vec![FOREIGN; SIZE];
    // With the disk in memory nobody waits, and all the rounds may fit before the readers have had a turn.
    let limit = scheduler::deadline(10_000);
    let are_reading = || READS.load(Ordering::Relaxed) > READERS as u64;
    for _ in
        (0..).take_while(|&round| round < ROUNDS || !are_reading() && scheduler::ticks() < limit)
    {
        cut.set_size(0).unwrap();
        fs::flush().unwrap();
        let other = create("ajeno.bin");
        other.write(Some(0), &foreign).unwrap();
        cut.write(Some(0), &own).unwrap();
        drop(other);
        delete("ajeno.bin").unwrap();
        fs::flush().unwrap();
    }
    GO_ON.store(false, Ordering::Relaxed);
    readers.into_iter().for_each(scheduler::join);
    assert!(are_reading());
    assert_eq!(STRANGE.load(Ordering::Relaxed), 0, "datos de otro archivo");
    drop(cut);
    delete("cortado.bin").unwrap();
}

fn full_disk() {
    let free = free_clusters();
    let opened = create("enorme");
    opened.write(Some(0), b"principio").unwrap();
    let (clusters, sectors) = fs::geometry().unwrap();
    let cluster = sectors as u64 * 512;
    let too_big = (clusters as u64 + 1) * cluster;
    assert_eq!(opened.set_size(too_big), Err(Status::DISK_FULL));
    assert_eq!(opened.set_size(5 << 30), Err(Status::DISK_FULL));
    // On a large disk, really filling it would take too long.
    if too_big < 100 << 20 {
        let rest = create("resto");
        rest.set_size((free as u64 - 101) * cluster).unwrap();
        assert_eq!(free_clusters(), 100);
        // It is discovered halfway through the allocation, and what was allocated has to be given
        // back.
        assert_eq!(opened.set_size(200 * cluster), Err(Status::DISK_FULL));
        assert_eq!(free_clusters(), 100);
        drop(rest);
        delete("resto").unwrap();
    }
    let mut text = [0; 20];
    assert_eq!(opened.read(0, &mut text), Ok(9));
    assert_eq!(&text[..9], b"principio");
    drop(opened);
    delete("enorme").unwrap();
    assert_eq!(free_clusters(), free, "se pierde espacio");
}

/// What version `number` of the `power_cuts` file contains.
fn version(number: u64) -> Vec<u8> {
    let mut data = number.to_le_bytes().to_vec();
    data.extend(pattern(1000 + number as usize * 777 % 60_000, number + 1));
    data
}

/// Writes without stopping until `cargo xtask test` cuts the power. On switching on again, the disk
/// must be healthy and the file being replaced, whole.
fn power_cuts() {
    const CURRENT: &str = r"Corte\actual.dat";
    let problems = fs::check().unwrap();
    assert!(problems.is_empty(), "disco dañado: {problems:?}");
    let folder = file::DIRECTORY_FILE;
    open("Corte", READ_WRITE, SHARE_ALL, file::OPEN_IF, folder).unwrap();
    let mut number = match fs::read_file(&alloc::format!(r"C:\{CURRENT}")) {
        Ok(data) => {
            let number = u64::from_le_bytes(data[..8].try_into().unwrap());
            assert!(data == version(number), "versión {number} a medias");
            number
        }
        Err(error) => {
            assert_eq!(error, Status::OBJECT_NAME_NOT_FOUND);
            0
        }
    };
    println!("recuperada: {number}.");
    loop {
        number += 1;
        // The way many programs save: in another file, which then takes its place.
        let new = open(
            r"Corte\nuevo.tmp",
            READ_WRITE | file::DELETE,
            SHARE_ALL,
            file::OVERWRITE_IF,
            0,
        );
        let new = new.unwrap();
        new.write(Some(0), &version(number)).unwrap();
        new.rename(&alloc::format!(r"\??\C:\{CURRENT}"), true)
            .unwrap();
        // And activity in the folder, so that it grows and holes are reused.
        let name = |number| alloc::format!(r"Corte\otro archivo más, el {number}.txt");
        create(&name(number)).write(Some(0), b"otro").unwrap();
        if number > 50 {
            // The first one may be missing, if a cut left it uncreated.
            let _ = delete(&name(number - 50));
        }
        if number.is_multiple_of(5) {
            fs::flush().unwrap();
            println!("asegurada: {number}.");
        }
    }
}

/// While a thread waits for the disk, another one with lower priority must be able to work. Without
/// DMA it cannot: the first one does not let go of the CPU.
fn others_run() {
    const PIECE: usize = 1 << 20;
    static COUNT: AtomicU64 = AtomicU64::new(0);
    static STOP: AtomicBool = AtomicBool::new(false);
    let opened = create("espera.dat");
    let data = pattern(PIECE, 1);
    let counter = spawn("de fondo", 1, || {
        while !STOP.load(Ordering::Relaxed) {
            COUNT.fetch_add(1, Ordering::Relaxed);
        }
    });
    let before = COUNT.load(Ordering::Relaxed);
    let mut counted = 0;
    // A fast disk answers almost everything before it is worth waiting: a single round may have no
    // wait at all.
    for _ in 0..5 {
        for index in 0..8 {
            opened.write(Some(index * PIECE as u64), &data).unwrap();
        }
        opened.flush().unwrap();
        counted = COUNT.load(Ordering::Relaxed) - before;
        if counted > 1000 {
            break;
        }
    }
    STOP.store(true, Ordering::Relaxed);
    scheduler::join(counter.unwrap());
    drop(opened);
    delete("espera.dat").unwrap();
    assert!(counted > 1000, "el disco acapara la CPU: {counted}");
}

/// Several threads using the disk at once, each with its own files.
fn parallel_files() {
    const THREADS: u64 = 6;
    let free = free_clusters();
    let work = |thread: u64| {
        for round in 0..12 {
            let name = alloc::format!("a la vez {thread}-{}.dat", round % 3);
            let length = 1 + ((thread * 31 + round * 17) % 40) as usize * 5003;
            let data = pattern(length, thread * 100 + round + 1);
            let opened = create(&name);
            opened.write(Some(0), &data).unwrap();
            if round % 4 == 0 {
                opened.flush().unwrap();
            }
            let mut found = alloc::vec![0; length];
            assert_eq!(opened.read(0, &mut found), Ok(length));
            assert!(found == data, "{name}, vuelta {round}");
        }
        for index in 0..3 {
            delete(&alloc::format!("a la vez {thread}-{index}.dat")).unwrap();
        }
    };
    let threads: Vec<_> = (0..THREADS)
        .map(|thread| spawn("con el disco", NORMAL, move || work(thread)).unwrap())
        .collect();
    threads.into_iter().for_each(scheduler::join);
    assert_eq!(free_clusters(), free, "se pierde espacio");
    assert!(fs::check().unwrap().is_empty());
}

/// Random operations on several files, compared with copies in memory.
fn random_files() {
    let free = free_clusters();
    // In a folder of its own: on deleting it, all the space must be recovered.
    let folder = file::DIRECTORY_FILE;
    open(
        "Azar",
        file::READ_ATTRIBUTES,
        SHARE_ALL,
        file::CREATE,
        folder,
    )
    .unwrap();
    let mut model: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut random = 0x5EED;
    for step in 0..1500 {
        let mut pick = |limit: u64| (next_random(&mut random) >> 8) % limit;
        let name = alloc::format!(r"Azar\Archivo al azar {}.dat", pick(8));
        match pick(10) {
            0 => {
                let expected = match model.remove(&name) {
                    Some(_) => Ok(()),
                    None => Err(Status::OBJECT_NAME_NOT_FOUND),
                };
                assert_eq!(delete(&name), expected);
            }
            1 => {
                let size = pick(9000) as usize;
                let opened = open(&name, READ_WRITE, SHARE_ALL, file::OPEN_IF, 0).unwrap();
                opened.set_size(size as u64).unwrap();
                model.entry(name).or_default().resize(size, 0);
            }
            2..6 => {
                let (at, length) = (pick(8000) as usize, 1 + pick(3000) as usize);
                let data = pattern(length, step + 1);
                let opened = open(&name, READ_WRITE, SHARE_ALL, file::OPEN_IF, 0).unwrap();
                opened.write(Some(at as u64), &data).unwrap();
                let copy = model.entry(name).or_default();
                copy.resize(copy.len().max(at + length), 0);
                copy[at..at + length].copy_from_slice(&data);
            }
            _ => match (
                fs::read_file(&alloc::format!(r"C:\{name}")),
                model.get(&name),
            ) {
                (Ok(read), Some(copy)) => assert!(read == *copy, "{name}, paso {step}"),
                (Err(Status::OBJECT_NAME_NOT_FOUND), None) => {}
                (result, _) => panic!("{name}, paso {step}: {:?}", result.err()),
            },
        }
        if step % 500 == 0 {
            fs::remount().unwrap();
        }
    }
    for (name, copy) in model {
        assert!(fs::read_file(&alloc::format!(r"C:\{name}")).unwrap() == copy);
        delete(&name).unwrap();
    }
    delete("Azar").unwrap();
    assert_eq!(free_clusters(), free, "se pierde espacio");
    let problems = fs::check().unwrap();
    assert!(problems.is_empty(), "disco dañado: {problems:?}");
}
