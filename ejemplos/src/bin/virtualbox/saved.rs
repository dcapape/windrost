//! The state of the machine is saved with all of this in use, and it has to go on when it comes back:
//! the files, those of the computer too, the sound, the network and what is shared with the window.

use super::*;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, Write};
use std::net::{TcpStream, UdpSocket};
use std::sync::atomic::AtomicBool;

#[link(name = "winmm")]
unsafe extern "system" {
    fn waveOutOpen(
        device: *mut usize,
        number: u32,
        format: *const [u16; 9],
        callback: usize,
        instance: usize,
        flags: u32,
    ) -> u32;
    fn waveOutPrepareHeader(device: usize, header: *mut Block, size: u32) -> u32;
    fn waveOutWrite(device: usize, header: *mut Block, size: u32) -> u32;
    fn waveOutGetPosition(device: usize, target: *mut [u32; 3], size: u32) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemTimePreciseAsFileTime(units: *mut i64);
}

/// `WAVEHDR`.
#[repr(C)]
struct Block {
    data: *const u8,
    length: u32,
    recorded: u32,
    user: usize,
    flags: u32,
    loops: u32,
    rest: [usize; 2],
}

fn say(what: &str, is_right: bool) {
    println!("{what}: {}", if is_right { "bien" } else { "mal" });
}

/// How far the clock is ahead of the counter that never jumps, in milliseconds.
fn ahead(start: Instant) -> i64 {
    const PER_MS: i64 = 10_000;
    let mut units = 0;
    // SAFETY: the pointer is valid during the call.
    unsafe { GetSystemTimePreciseAsFileTime(&mut units) };
    units / PER_MS - start.elapsed().as_millis() as i64
}

/// Something that sounds without end. Returns the device.
fn play() -> usize {
    const RATE: u16 = 48_000;
    const FRAME: u16 = 4;
    const LOOP: u32 = 4 | 8;
    let per_second = u32::from(RATE) * u32::from(FRAME);
    let [low, high] = [per_second as u16, (per_second >> 16) as u16];
    let format = [1, 2, RATE, 0, low, high, FRAME, 16, 0];
    let data = vec![0_u8; per_second as usize].leak();
    let block = Box::leak(Box::new(Block {
        data: data.as_ptr(),
        length: per_second,
        recorded: 0,
        user: 0,
        flags: 0,
        loops: 0,
        rest: [0; 2],
    }));
    let size = size_of::<Block>() as u32;
    let mut device = 0;
    // SAFETY: the sound and its block last as long as the program.
    let errors = unsafe {
        [
            waveOutOpen(&mut device, u32::MAX, &format, 0, 0, 0),
            waveOutPrepareHeader(device, block, size),
            {
                block.flags |= LOOP;
                block.loops = u32::MAX;
                waveOutWrite(device, block, size)
            },
        ]
    };
    assert_eq!(errors, [0; 3], "no se puede tocar");
    device
}

/// What has sounded during a second, in milliseconds.
fn sounded(device: usize) -> u32 {
    const SAMPLES: u32 = 2;
    let position = || {
        let mut time = [SAMPLES, 0, 0];
        // SAFETY: the structure has that size.
        unsafe { waveOutGetPosition(device, &mut time, 12) };
        time[1]
    };
    let before = position();
    sleep(Duration::from_secs(1));
    position().wrapping_sub(before) / 48
}

fn is_playing(device: usize) -> bool {
    let sounded = sounded(device);
    let is_right = (800..1300).contains(&sounded);
    if !is_right {
        println!("ha sonado {sounded} ms");
    }
    is_right
}

/// Whether the server of the test gives back what it is sent. It can be lost on the way.
fn has_network(server: &str) -> bool {
    let answers = |socket: &UdpSocket| {
        let mut answer = [0; 16];
        let is_sent = socket.send_to(b"hola", server).is_ok();
        is_sent
            && socket
                .recv(&mut answer)
                .is_ok_and(|size| &answer[..size] == b"hola")
    };
    let socket = UdpSocket::bind("0.0.0.0:0").unwrap();
    let second = Duration::from_secs(1);
    socket.set_read_timeout(Some(second)).unwrap();
    (0..15).any(|_| answers(&socket)) && TcpStream::connect(server).is_ok()
}

fn read_all(file: &mut File) -> std::io::Result<String> {
    let mut text = String::new();
    file.rewind()?;
    file.read_to_string(&mut text)?;
    Ok(text)
}

/// Writes in `C:` all the time, and reads it again. Says what goes wrong.
fn keep_writing(path: &'static str, is_over: &'static AtomicBool) -> std::thread::JoinHandle<bool> {
    const SIZE: usize = 300_000;
    spawn(move || {
        let mut turn = 0_u32;
        while !is_over.load(SeqCst) {
            turn += 1;
            let data: Vec<u8> = (0..SIZE)
                .map(|at| ((at as u32 * turn) >> 3) as u8)
                .collect();
            let done = fs::write(path, &data).and_then(|()| {
                File::options().write(true).open(path)?.sync_all()?;
                fs::read(path)
            });
            match done {
                Ok(found) if found == data => {}
                Ok(_) => {
                    println!("la vuelta {turn} se lee mal");
                    return false;
                }
                Err(error) => {
                    println!("la vuelta {turn}: {error}");
                    return false;
                }
            }
        }
        turn > 20
    })
}

/// With `all`, also what the machine shares with its window; in the others, only its devices change.
pub fn saved(server: &str, all: bool) {
    static IS_OVER: AtomicBool = AtomicBool::new(false);
    const OUTSIDE: &str = r"E:\abierto.txt";
    let window = open_window(watch);
    let device = play();
    say("suena", is_playing(device));
    say("red", has_network(server));
    wait_pointer("poner el puntero", [300, 200]);
    let mut outside = all.then(|| {
        let mut options = OpenOptions::new();
        let options = options.read(true).write(true).create(true).truncate(true);
        options.open(OUTSIDE).unwrap()
    });
    if let Some(file) = &mut outside {
        file.write_all(b"antes").unwrap();
    }
    let writer = keep_writing(r"C:\Temp\saved-state.bin", &IS_OVER);
    let start = Instant::now();
    sleep(Duration::from_secs(1));
    let before = ahead(start);

    println!("guardar el estado");
    let mut moved = 0;
    wait(|| {
        moved = ahead(start) - before;
        moved > 2_000
    });
    println!("el reloj se ha movido {moved} ms");
    say("reloj", (5_000..60_000).contains(&moved));

    say("sigue sonando", is_playing(device));
    say("red al volver", has_network(server));
    wait_pointer("poner el puntero al volver", [500, 300]);
    CLICK.store(0, SeqCst);
    println!("pulsar al volver");
    say("pulsado al volver", wait(|| CLICK.load(SeqCst) != 0));
    wait_size("agrandar al volver", [1200, 850]);
    wait_pointer("poner en la grande", [1100, 800]);
    if let Some(file) = &mut outside {
        let was_there = read_all(file).is_ok_and(|text| text == "antes");
        let is_written = file.write_all(" y después".as_bytes()).is_ok();
        say("archivo de fuera", was_there && is_written);
        let names = fs::read_dir(r"E:\").map(|all| all.flatten().count());
        say("carpeta de fuera", names.is_ok_and(|count| count > 1));
        println!("mirar desde fuera");
        wait_text("copiar fuera", "copiado fuera");
        copy(window, "copiado dentro");
        println!("copiado dentro");
        sleep(Duration::from_secs(1));
    }
    IS_OVER.store(true, SeqCst);
    say("disco", writer.join().unwrap());
}
