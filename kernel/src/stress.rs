//! Pruebas con muchos hilos y procesos a la vez: `prueba=esfuerzo`. Buscan lo que solo
//! falla cuando dos procesadores coinciden, así que repiten mucho cosas pequeñas.

use crate::arch::{cpu, processor};
use crate::code;
use crate::memory::{SCRATCH_BASE, frames, heap, paging, phys_to_virt};
use crate::scheduler::{self, NORMAL, ThreadId, spawn};
use crate::sync::{Mutex, SpinLock};
use crate::tests::{Test, available_frames, next_random, start_code};
use crate::{fs, process, time};
use alloc::vec::Vec;
use comun::nt::Status;
use core::arch::asm;
use core::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering};

pub const TESTS: [Test; 10] = [
    ("todos iguales", same_setup),
    ("reparto", spreading),
    ("la misma hora", same_time),
    ("cerrojos", locks),
    ("esperas y avisos", ping_pong),
    ("páginas que cambian", changing_pages),
    ("hilos efímeros", brief_threads),
    ("terminar procesos", killing),
    ("programas a la vez", many_programs),
    ("programa con muchos hilos", busy_program),
];

/// Lanza hilos que reciben su número y espera a que acaben.
fn together(count: usize, work: impl Fn(usize) + Copy + Send + 'static) {
    let threads: Vec<ThreadId> = (0..count)
        .map(|index| spawn("esfuerzo", NORMAL, move || work(index)).unwrap())
        .collect();
    threads.into_iter().for_each(scheduler::join);
}

/// Los registros que deciden qué permite cada procesador son los mismos en todos.
fn same_setup() {
    const EFER: u32 = 0xC000_0080;
    const CACHING: u32 = 0x277;
    let read = |index: usize| {
        let before = scheduler::set_current_affinity(1 << index);
        let (cr0, cr4): (u64, u64);
        // SAFETY: solo se leen registros que existen en cualquier CPU de 64 bits.
        let registers = unsafe {
            asm!("mov {}, cr0", "mov {}, cr4", out(reg) cr0, out(reg) cr4);
            [cr0, cr4, cpu::read_msr(EFER), cpu::read_msr(CACHING)]
        };
        scheduler::set_current_affinity(before);
        registers
    };
    for index in 1..processor::count() {
        let (found, expected) = (read(index), read(0));
        assert_eq!(
            found, expected,
            "procesador {index}: {found:x?} {expected:x?}"
        );
    }
}

/// Un hilo corre donde se le dice, y varios se reparten entre todos los procesadores.
fn spreading() {
    let count = processor::count();
    for _ in 0..50 {
        for index in 0..count {
            let before = scheduler::set_current_affinity(1 << index);
            assert_eq!(processor::index(), index, "está en otro procesador");
            scheduler::set_current_affinity(before);
        }
    }
    static SEEN: AtomicU64 = AtomicU64::new(0);
    let limit = scheduler::deadline(3000);
    together(2 * count, move |_| {
        while SEEN.load(Ordering::Relaxed) != processor::all() {
            SEEN.fetch_or(1 << processor::index(), Ordering::Relaxed);
            assert!(scheduler::ticks() < limit, "hay procesadores sin usar");
        }
    });
}

/// La hora no retrocede al mirarla desde otro procesador.
fn same_time() {
    static LATEST: AtomicI64 = AtomicI64::new(0);
    together(2 * processor::count(), |_| {
        for _ in 0..50_000 {
            let seen = LATEST.load(Ordering::SeqCst);
            let now = time::uptime();
            assert!(now >= seen, "la hora retrocede: de {seen} a {now}");
            LATEST.fetch_max(now, Ordering::SeqCst);
        }
    });
}

fn locks() {
    const THREADS: usize = 12;
    const ROUNDS: u64 = 3000;
    static SLOW: Mutex<[u64; 2]> = Mutex::new([0; 2]);
    static QUICK: SpinLock<[u64; 2]> = SpinLock::new([0; 2]);
    together(THREADS, |index| {
        let mut random = index as u64 + 1;
        for _ in 0..ROUNDS {
            {
                let mut pair = SLOW.lock();
                assert_eq!(pair[0], pair[1], "dos hilos con el mismo cerrojo");
                pair[0] += 1;
                match next_random(&mut random) % 256 {
                    0 => scheduler::sleep_ms(1),
                    1..32 => scheduler::yield_now(),
                    _ => {}
                }
                pair[1] += 1;
            }
            let mut pair = QUICK.lock();
            assert_eq!(pair[0], pair[1], "dos procesadores con el mismo cerrojo");
            pair[0] += 1;
            pair[1] += 1;
        }
    });
    let expected = [THREADS as u64 * ROUNDS; 2];
    assert_eq!(*SLOW.lock(), expected);
    assert_eq!(*QUICK.lock(), expected);
}

/// Parejas que se pasan el turno. Si un aviso se pierde, se quedan esperando.
fn ping_pong() {
    const PAIRS: usize = 6;
    const ROUNDS: u64 = 4000;
    static TURNS: [AtomicU64; PAIRS] = [const { AtomicU64::new(0) }; PAIRS];
    together(2 * PAIRS, |index| {
        let turn = &TURNS[index / 2];
        let key = turn.as_ptr() as usize;
        for round in 0..ROUNDS {
            let mine = 2 * round + index as u64 % 2;
            while turn.load(Ordering::Acquire) != mine {
                scheduler::block_while(key, || turn.load(Ordering::Acquire) != mine);
            }
            turn.store(mine + 1, Ordering::Release);
            scheduler::wake(key);
        }
    });
}

/// Una dirección cambia de memoria mientras la leen todos los procesadores. Ninguno puede
/// seguir viendo la de antes.
fn changing_pages() {
    const ROUNDS: usize = 3000;
    static ROUND: AtomicUsize = AtomicUsize::new(0);
    static DONE: AtomicUsize = AtomicUsize::new(0);
    let wait = |what: &AtomicUsize, value| {
        while what.load(Ordering::Acquire) != value {
            scheduler::yield_now();
        }
    };
    let readers = processor::count();
    let marked = [1, 2].map(|mark| {
        let frame = frames::allocate().unwrap();
        // SAFETY: el marco es nuestro.
        unsafe { phys_to_virt::<u64>(frame).write(mark) };
        frame
    });
    let writer = spawn("cambia páginas", NORMAL, move || {
        let root = paging::kernel_root();
        for round in 1..=ROUNDS {
            paging::map(root, SCRATCH_BASE, marked[round % 2], paging::WRITE).unwrap();
            DONE.store(0, Ordering::Release);
            ROUND.store(round, Ordering::Release);
            wait(&DONE, readers);
            // SAFETY: los demás esperan a la vuelta siguiente.
            unsafe { paging::unmap(root, SCRATCH_BASE) };
        }
    });
    together(readers, move |index| {
        scheduler::set_current_affinity(1 << index);
        for round in 1..=ROUNDS {
            wait(&ROUND, round);
            // SAFETY: está mapeada hasta que hayan leído todos.
            let found = unsafe { (SCRATCH_BASE as *const u64).read_volatile() };
            assert_eq!(
                found,
                round as u64 % 2 + 1,
                "memoria de antes, vuelta {round}"
            );
            DONE.fetch_add(1, Ordering::AcqRel);
        }
    });
    scheduler::join(writer.unwrap());
    for frame in marked {
        // SAFETY: ya no está en ninguna tabla.
        unsafe { frames::free(frame) };
    }
}

/// Repite algo hasta que ya no gaste memoria nueva, y comprueba que no se pierde.
fn without_leaks(action: impl Fn()) {
    // Según cómo coincidan los hilos hacen falta más o menos tablas de páginas, que se
    // conservan. Lo que se pierda de verdad se pierde en todas las vueltas.
    let mut measures: Vec<(usize, usize)> = Vec::with_capacity(6);
    while measures.len() < measures.capacity() {
        action();
        // Lo de los últimos hilos se libera cuando algún procesador no tiene nada que hacer.
        scheduler::sleep_ms(50);
        drop(process::all()); // olvida los terminados
        let now = (available_frames(), heap::stats().0);
        if measures.iter().any(|old| now.0 >= old.0 && now.1 <= old.1) {
            return;
        }
        measures.push(now);
    }
    panic!("se pierde memoria: {measures:?}");
}

fn brief_threads() {
    without_leaks(|| {
        together(6, |index| {
            for round in 0..100 {
                let data = alloc::vec![index as u8; 100 * round];
                let check = move || assert!(data.iter().all(|&byte| byte == index as u8));
                scheduler::join(spawn("efímero", NORMAL, check).unwrap());
            }
        });
    });
}

/// Programas que no acaban nunca ni llaman al sistema: hay que pararlos desde fuera.
fn killing() {
    without_leaks(|| {
        for round in 0..15 {
            let endless = code!("2:", "inc rcx", "jmp 2b");
            let running: Vec<_> = (0..2 * processor::count() + 1)
                .map(|_| start_code(endless, 0))
                .collect();
            if round % 3 != 0 {
                scheduler::sleep_ms(5);
            }
            let status = Status(1000 + round);
            running.iter().for_each(|process| process.finish(status));
            for process in running {
                assert_eq!(process::wait(&process), status);
            }
        }
    });
}

fn many_programs() {
    static STOP: AtomicBool = AtomicBool::new(false);
    without_leaks(|| {
        STOP.store(false, Ordering::Relaxed);
        let disk = spawn("con el disco", NORMAL, || {
            while !STOP.load(Ordering::Relaxed) {
                fs::flush().unwrap();
                scheduler::sleep_ms(3);
            }
        });
        together(6, |index| {
            const PROGRAMS: [(&str, &str, u32); 4] = [
                (r"C:\Pruebas\hola.exe", "", 0),
                (r"C:\Pruebas\hilos.exe", "", 0xE123_4567),
                (r"C:\Pruebas\pruebas.exe", "abc", 103),
                (r"C:\Pruebas\minimo.exe", "", 42),
            ];
            for round in 0..4 {
                let (path, arguments, code) = PROGRAMS[(index + round) % PROGRAMS.len()];
                assert_eq!(
                    process::run(path, arguments, false),
                    Ok(Status(code)),
                    "{path}"
                );
            }
        });
        STOP.store(true, Ordering::Relaxed);
        scheduler::join(disk.unwrap());
        fs::flush().unwrap();
    });
}

fn busy_program() {
    for _ in 0..2 {
        let status = process::run(r"C:\Pruebas\esfuerzo.exe", "", false);
        assert_eq!(status, Ok(Status(0)));
    }
}
