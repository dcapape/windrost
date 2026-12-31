#![no_std]
#![no_main]

extern crate alloc;

mod arch;
mod benchmark;
mod bluetooth;
mod console;
mod desktop;
mod device;
mod display;
mod driver;
mod drm;
mod exception;
mod firmware;
mod fs;
mod gpu;
mod helper;
mod host;
mod i2c;
mod information;
mod input;
mod job;
mod kept;
mod keyboard;
mod layouts;
mod letters;
mod limine;
mod memory;
mod net;
mod object;
mod pe;
mod picture;
mod pipe;
mod pointer;
mod port;
mod power;
mod process;
mod radeon;
mod redirector;
mod report;
mod scheduler;
mod second;
mod section;
mod security;
mod serial;
mod shared_page;
mod sound;
mod stack;
mod stress;
mod sync;
mod syscall;
mod terminal;
mod tests;
mod time;
mod touchpad;
mod usb;
mod virtio;
mod wait;
mod wifi;
mod window;

use arch::{apic, cpu, interrupts, pic, processor};
use comun::nt::{Status, file, integrity};
use core::panic::PanicInfo;
use memory::{PAGE_SIZE, frames};

/// Entry point. Limine jumps here in 64-bit mode, with paging enabled, interrupts disabled and a
/// stack of at least 64 KiB.
#[unsafe(no_mangle)]
extern "C" fn kmain() -> ! {
    // SAFETY: it is the first thing done.
    unsafe { processor::init() };
    serial::init();
    assert!(
        limine::base_revision_supported(),
        "Limine no admite la revisión de protocolo pedida"
    );
    display::set_first();
    match limine::framebuffer() {
        Some(fb) => {
            console::init(fb);
            println!("windrost {}", env!("CARGO_PKG_VERSION"));
            println!("Pantalla: {}x{}, {} bpp", fb.width, fb.height, fb.bpp);
        }
        None => println!("windrost: sin framebuffer: solo hay salida por el puerto serie"),
    }

    report::step("memoria");
    // SAFETY: it runs only once, in this order and without interrupts.
    unsafe {
        interrupts::init();
        memory::init();
        arch::syscall::init();
    }
    report::step("temporizador");
    let (free, total) = frames::stats();
    let mib = |frames: usize| (frames as u64 * PAGE_SIZE) >> 20;
    println!("Memoria: {} MiB libres de {} MiB", mib(free), mib(total));

    pic::init();
    let hz = apic::init().expect("sin memoria para el APIC");
    println!(
        "Temporizador: {} kHz, {} tics por segundo",
        hz / 1000,
        scheduler::TICKS_PER_SECOND
    );
    scheduler::init().expect("sin memoria para el planificador");
    // SAFETY: the IDT is loaded and no locks are held.
    unsafe { cpu::enable_interrupts() };

    report::step("reloj");
    time::init();
    report::step("procesadores");
    match processor::start_others() {
        1 => println!("Procesadores: 1"),
        count => println!("Procesadores: {count}, todos en marcha"),
    }
    shared_page::init().expect("sin memoria para la página compartida");
    report::step("teclado y ratón PS/2");
    desktop::init().expect("sin memoria para el escritorio");
    input::init().expect("sin memoria para la entrada");
    report::step("archivos");
    match fs::init() {
        Ok(size) => {
            println!("Disco: C:, {} MiB", size >> 20);
            match fs::install(limine::modules()) {
                Ok(count) => {
                    if count > 0 {
                        println!("Archivos del sistema actualizados: {count}");
                    }
                    // They are already on disk. The kernel tests do use them again.
                    if !limine::command_line().starts_with("prueba=") {
                        for (_, data) in limine::modules() {
                            // SAFETY: nobody else looks at them.
                            unsafe { frames::reclaim(data) };
                        }
                    }
                }
                Err(error) => println!("No se pueden instalar los archivos: {:#x}", error.0),
            }
        }
        Err(Status::NO_SUCH_FILE) => println!("Disco: no hay"),
        // It has already said why.
        Err(_) => println!("Disco: ninguno vale para C:"),
    }

    display::restore();
    layouts::restore();
    pointer::restore();
    kept::init();
    host::init();
    power::init().expect("sin memoria para el apagado");

    report::step("red");
    match net::init() {
        // The report may be shared: only who has made it.
        Ok(Some([a, b, c, ..])) if report::is_on() => println!("Red: {a:02x}:{b:02x}:{c:02x}…"),
        Ok(Some([a, b, c, d, e, f])) => {
            println!("Red: {a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{f:02x}");
        }
        Ok(None) => println!("Red: no hay"),
        Err(_) => println!("Red: no hay memoria"),
    }
    report::step("tarjeta gráfica");
    match gpu::init() {
        Ok(true) => println!("GPU: virtio-gpu, con Vulkan"),
        Ok(false) => println!("GPU: no hay"),
        Err(_) => println!("GPU: no hay memoria"),
    }
    radeon::init();
    report::step("sonido");
    match sound::init() {
        Ok(Some(name)) => println!("Sonido: {name}"),
        Ok(None) => println!("Sonido: no hay"),
        Err(error) => println!("Sonido: {error}"),
    }

    report::step("wifi");
    let (wireless, serial) = wifi::init(second::Second::find());
    if let Some((name, [a, b, c, d, e, f])) = wireless {
        println!("Wifi: tarjeta {name}, {a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{f:02x}");
    }
    wifi::slot::init();

    report::step("USB y Bluetooth");
    bluetooth::init();
    match usb::init(serial) {
        0 => println!("USB: no hay"),
        1 => println!("USB: xHCI"),
        count => println!("USB: xHCI, {count} controladores"),
    }
    report::step("panel táctil");
    touchpad::init().expect("sin memoria para el panel táctil");
    report::show();

    let command = limine::command_line();
    if command.starts_with("prueba=") {
        tests::run(command);
    } else {
        start_page_file();
        let programs = command.strip_prefix("run=");
        if programs.is_none() {
            // What has been chosen for the card is in the registry, and the clock waits for the
            // network: here nobody waits for either. Without memory for it, the time stays as it is.
            net::hold();
            let start = scheduler::spawn("hora", scheduler::NORMAL, || {
                _ = process::run(NETWORK, "arranque", false, integrity::HIGH);
                net::go_on();
                _ = process::run(CLOCK, "/arranque", false, integrity::HIGH);
            });
            if start.is_err() {
                net::go_on();
            }
            // The services and the scheduled tasks that start on their own. Without it, whoever
            // needs one opens it.
            _ = process::start_service(comun::keeper::MANAGER_INDEX);
            if is_installed(UPDATES) {
                // Without memory for it, the apps stay as they are.
                _ = scheduler::spawn("actualizaciones", scheduler::NORMAL, keep_updates);
            }
            if is_installed(DESKTOP) {
                keep_desktop();
            }
        }
        match programs {
            Some(programs) => run_programs(programs),
            None if is_installed(SHELL) => {
                keep_open(SHELL);
                scheduler::exit();
            }
            None => {
                run_programs(DEFAULT_PROGRAMS);
                println!("Para que al encender se abra un intérprete de comandos, desde Windows:");
                println!("  cargo xtask gestor install brush");
                println!("  cargo xtask run");
            }
        }
        // Whoever waits for the next line may cut the power on seeing it.
        if let Err(error) = fs::flush()
            && error != Status::OBJECT_PATH_NOT_FOUND
        {
            println!("Disco: error {:#x} al guardar", error.0);
        }
        // `cargo xtask test` waits for this line to consider the boot successful.
        println!("[ok] programas completados");
    }
    scheduler::exit()
}

const DEFAULT_PROGRAMS: &str = r"C:\Pruebas\hola-nt.exe;C:\Pruebas\hola.exe";
/// What is opened at power-on if nothing else is requested. `gestor.exe` installs it.
const SHELL: &str = r"C:\Program Files\Gestor\brush\brush.exe";
/// And before it, the desktop, which comes with windrost.
const DESKTOP: &str = r"C:\Windows\RustShell\rust-shell.exe";

/// It uses the address that has been chosen for the card, if there is one.
const NETWORK: &str = r"C:\Windows\System32\netsh.exe";

/// It reads in the registry what page file there has to be, and asks the kernel for it.
const SESSION: &str = r"C:\Windows\System32\smss.exe";

/// Before any other program, because they may need it. The kernel tests do without it: they count
/// the free memory, and mount the disk again.
fn start_page_file() {
    if limine::has(limine::IN_MEMORY) || fs::flush().is_err() {
        return;
    }
    if is_installed(SESSION) && process::run(SESSION, "", false, integrity::HIGH).is_ok() {
        return;
    }
    if let Err(error) = memory::swap::create(r"\??\C:\pagefile.sys", 0, 0) {
        println!("Archivo de paginación: no hay ({:#x})", error.0);
    }
}

/// It sets the time over the network, if the user has asked for it.
const CLOCK: &str = r"C:\Windows\System32\w32tm.exe";

/// It looks for new versions of the apps, and installs them if the user wants. This is its service,
/// and the user opens its window.
const UPDATES: &str = r"C:\Windows\System32\windrost-update.exe";

/// Opens the service again if it closes, except right after opening: it would do so again.
fn keep_updates() {
    const TOO_SOON: u64 = 10 * scheduler::TICKS_PER_SECOND;
    loop {
        let start = scheduler::ticks();
        let result = process::run(UPDATES, "/servicio", false, integrity::HIGH);
        // It is one of the programs that are closed.
        if power::is_ending() {
            return;
        }
        if scheduler::ticks() < start + TOO_SOON {
            println!("Windrost Update: el servicio no se queda abierto: {result:x?}");
            return;
        }
    }
}

fn is_installed(program: &str) -> bool {
    let options = fs::OpenOptions {
        access: file::READ_ATTRIBUTES,
        share: file::SHARE_READ | file::SHARE_WRITE,
        disposition: file::OPEN,
        options: file::NON_DIRECTORY_FILE,
        attributes: 0,
    };
    fs::open(&alloc::format!(r"\??\{program}"), &options).is_ok()
}

/// Opens the desktop and opens it again each time it closes. It stops if it closes right after
/// opening: it has failed, and would do so again.
fn keep_desktop() {
    /// Ten seconds, in the units of `time::uptime`.
    const TOO_SOON: i64 = 10 * 10_000_000;
    loop {
        let start = time::uptime();
        // As in Windows, neither it nor what is opened from it can change the system: whatever
        // needs to has to ask for permission (see `usuario/uac`).
        run_program(DESKTOP, integrity::MEDIUM);
        if time::uptime() - start < TOO_SOON {
            break;
        }
    }
    println!("El escritorio se ha cerrado nada más abrirse: se sigue sin él.");
}

/// Opens an interactive program and opens it again each time it is exited. It stops if it closes
/// without having read any key: it has failed, and would do so again.
fn keep_open(program: &str) {
    loop {
        let main = console::Shared::MAIN;
        let before = main.input.keys_read();
        // Without the desktop there is nowhere to ask for permission.
        run_program(&alloc::format!("\"{program}\""), integrity::HIGH);
        if main.input.keys_read() == before {
            break;
        }
    }
    println!("{program} se ha cerrado sin leer ninguna tecla: no se vuelve a abrir.");
    println!("Apaga y enciende para probar otra vez. Si sigue igual, instálalo de nuevo:");
    println!("  cargo xtask gestor remove brush");
    println!("  cargo xtask gestor install brush");
    println!("  cargo xtask run");
}

/// Several programs are separated with semicolons. Whoever chooses them has the machine: they have no
/// limits.
fn run_programs(programs: &str) {
    let programs = programs.split(';');
    programs.for_each(|program| run_program(program, integrity::HIGH));
}

/// Runs a command line: the path of a program, in quotes if it has spaces, and its arguments. With
/// `<nul` at the end, the program cannot read from the keyboard.
fn run_program(line: &str, level: u32) {
    println!("> {line}");
    let (line, interactive) = match line.strip_suffix(" <nul") {
        Some(line) => (line, false),
        None => (line, true),
    };
    let quoted = line.strip_prefix('"').and_then(|rest| rest.split_once('"'));
    let (path, arguments) = match quoted {
        Some((path, arguments)) => (path, arguments.trim_start()),
        None => line.split_once(' ').unwrap_or((line, "")),
    };
    // Neither this one nor those after it are opened if the machine is about to be turned off.
    power::wait_if_ending();
    let result = process::run(path, arguments, interactive, level);
    power::wait_if_ending();
    console::reset();
    match result {
        Ok(status) => println!("[código de salida: {:#x}]", status.0),
        Err(error) => println!("[no se puede ejecutar: error {:#x}]", error.0),
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    // SAFETY: there is no return from here.
    unsafe { console::enter_panic() };
    // SAFETY: `enter_panic` has disabled interrupts.
    let name = unsafe { scheduler::current_name() };
    println!("\n*** PÁNICO DEL NÚCLEO ***\nHilo: {name}\n{info}");
    cpu::halt()
}
