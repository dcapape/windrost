//! Un programa de Rust corriente, con su biblioteca estándar completa. El resultado
//! debe ser el mismo en Windows y en mi-os.

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Barrier, Condvar, Mutex, RwLock, mpsc};
use std::time::{Duration, Instant, SystemTime};
use std::{env, panic, thread};

fn main() -> io::Result<()> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    println!("argumentos: {arguments:?}");
    numbers();
    threads();
    panics();
    files()?;
    time();
    environment();
    let lines: Vec<_> = io::stdin().lock().lines().collect::<Result<_, _>>()?;
    println!("entrada: {lines:?}");
    println!("adiós");
    std::process::exit(7)
}

fn numbers() {
    let x = 2_f64.powf(0.5);
    println!("{x} {:.3} {:?} {:e}", x.sin(), x.ln(), x.exp());
    println!("{:?} {:?}", 0.1 + 0.2, "1e-7".parse::<f64>());
    println!("{:>8}|{:<8}|{:^8}|{:#x}|{:08b}", 1, 2, 3, 255, 5);
    let mut words = BTreeMap::new();
    for word in "uno dos uno tres dos uno".split(' ') {
        *words.entry(word).or_insert(0) += 1;
    }
    println!("{words:?}");
    let squares: HashMap<u32, u32> = (0..100).map(|i| (i, i * i)).collect();
    println!("{} {}", squares.len(), squares.values().sum::<u32>());
    println!("ñandú {} {}", "ÁRBOL".to_lowercase(), '€'.len_utf8());
}

fn threads() {
    let total: u32 = (0..8)
        .map(|i| thread::spawn(move || (0..1000).map(|j| i * j % 7).sum::<u32>()))
        .collect::<Vec<_>>()
        .into_iter()
        .map(|thread| thread.join().unwrap())
        .sum();
    println!("hilos: {total}");

    let (sender, receiver) = mpsc::channel();
    for i in 0..4 {
        let sender = sender.clone();
        thread::spawn(move || (0..10).for_each(|j| sender.send(i * 10 + j).unwrap()));
    }
    drop(sender);
    println!("canal: {}", receiver.iter().sum::<i32>());

    let shared = Arc::new((Mutex::new(0), Condvar::new()));
    let other = shared.clone();
    let waiter = thread::spawn(move || {
        let (number, changed) = &*other;
        let guard = changed.wait_while(number.lock().unwrap(), |n| *n < 5);
        *guard.unwrap()
    });
    for _ in 0..5 {
        thread::sleep(Duration::from_millis(2));
        *shared.0.lock().unwrap() += 1;
        shared.1.notify_all();
    }
    println!("condición: {}", waiter.join().unwrap());

    let (barrier, leaders) = (Barrier::new(3), AtomicU32::new(0));
    let table = RwLock::new(vec![1, 2, 3]);
    thread::scope(|scope| {
        for i in 0..3 {
            let (barrier, leaders, table) = (&barrier, &leaders, &table);
            scope.spawn(move || {
                if barrier.wait().is_leader() {
                    leaders.fetch_add(1, Ordering::Relaxed);
                }
                table.write().unwrap().push(i);
            });
        }
    });
    let count = table.into_inner().unwrap().len();
    println!("barrera: {} {count}", leaders.into_inner());

    thread_local!(static LOCAL: std::cell::Cell<u32> = const { std::cell::Cell::new(1) });
    LOCAL.set(5);
    let inner = thread::Builder::new().name("con-nombre".into());
    let inner = inner.spawn(|| (LOCAL.get(), thread::current().name().map(str::to_owned)));
    println!(
        "local: {} {:?}",
        LOCAL.get(),
        inner.unwrap().join().unwrap()
    );
}

struct Noisy(&'static str);

impl Drop for Noisy {
    fn drop(&mut self) {
        println!("se suelta {}", self.0);
    }
}

fn panics() {
    panic::set_hook(Box::new(|info| {
        let text = info.payload_as_str().unwrap_or("(otro)");
        println!("pánico: {text}");
    }));
    let result = panic::catch_unwind(|| {
        let _outer = Noisy("lo de fuera");
        let numbers = [1, 2, 3];
        let _inner = Noisy("lo de dentro");
        numbers.iter().map(|n| 10 / (n - 1)).sum::<i32>()
    });
    println!("{}", result.is_err());
    let index = env::args().count() + 10;
    let thread = thread::spawn(move || [1, 2, 3][index]);
    println!("{}", thread.join().is_err());
}

fn files() -> io::Result<()> {
    let folder = env::current_dir()?.join("prueba-rust");
    fs::create_dir_all(folder.join("a/b/c"))?;
    let path = folder.join("a/uno.txt");
    fs::write(&path, "primera\nsegunda\ntercera\n")?;
    let mut file = OpenOptions::new().append(true).open(&path)?;
    writeln!(file, "cuarta")?;
    drop(file);
    for line in BufReader::new(File::open(&path)?).lines() {
        print!("[{}]", line?);
    }
    println!(" {}", fs::metadata(&path)?.len());
    let mut file = File::options().read(true).write(true).open(&path)?;
    file.seek(SeekFrom::Start(8))?;
    file.write_all(b"SEGUNDA")?;
    file.seek(SeekFrom::End(-7))?;
    let mut rest = String::new();
    file.read_to_string(&mut rest)?;
    println!("{rest:?} {}", file.stream_position()?);
    file.set_len(5)?;
    drop(file);
    println!("{:?}", fs::read_to_string(&path)?);
    println!("{}", fs::copy(&path, folder.join("dos.txt"))?);
    fs::rename(&path, folder.join("tres.txt"))?;
    let entries = fs::read_dir(&folder)?;
    let entry = |entry: fs::DirEntry| Ok((entry.file_name(), entry.file_type()?.is_dir()));
    let mut names = entries
        .map(|found| found.and_then(entry))
        .collect::<io::Result<Vec<_>>>()?;
    names.sort();
    println!("{names:?}");
    let copy = folder.join("dos.txt");
    let saved = File::options().append(true).open(&copy)?.sync_all();
    println!("{saved:?} {:?}", File::open(&copy)?.sync_all());
    let missing = File::open(&path).unwrap_err();
    println!("{:?} {:?}", missing.kind(), missing.raw_os_error());
    let exists = fs::create_dir(&folder).unwrap_err();
    println!("{}", exists.kind() == ErrorKind::AlreadyExists);
    let real = fs::canonicalize(folder.join("a/../dos.txt"))?;
    println!("{:?} {}", real.file_name(), real.is_absolute());
    fs::remove_dir_all(&folder)?;
    println!("{}", folder.exists());
    Ok(())
}

fn time() {
    let start = Instant::now();
    thread::sleep(Duration::from_millis(30));
    let elapsed = start.elapsed();
    println!(
        "{}",
        elapsed >= Duration::from_millis(29) && elapsed.as_secs() < 5
    );
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    println!("{}", since.is_ok_and(|t| t.as_secs() > 1_700_000_000));
}

fn environment() {
    // SAFETY: a estas alturas no queda ningún otro hilo.
    unsafe { env::set_var("PRUEBA_RUST", "sí") };
    println!(
        "{:?} {:?}",
        env::var("prueba_rust"),
        env::var("NO_EXISTE_ESTA")
    );
    let program = env::current_exe().map(|path| path.file_name().map(ToOwned::to_owned));
    println!("{program:?}");
}
