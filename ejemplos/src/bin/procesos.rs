//! Child processes and pipes with the Rust standard library. The result must be the same on Windows
//! and on windrost.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, thread};

const MANY: usize = 300_000;

fn main() -> io::Result<()> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["greet", ref names @ ..] => {
            println!("hola, {}", names.join(" y "));
            eprintln!("variable: {:?}", env::var("PRUEBA_HIJO"));
            std::process::exit(5);
        }
        ["repeat"] => {
            for line in io::stdin().lock().lines() {
                println!("<{}>", line?.to_uppercase());
            }
        }
        ["flood"] => {
            // More than fits in a pipe, and through both at once.
            let writer = thread::spawn(|| io::stderr().write_all(&vec![b'e'; MANY]));
            io::stdout().write_all(&vec![b's'; MANY])?;
            writer.join().unwrap()?;
        }
        ["wait"] => thread::sleep(Duration::from_secs(60)),
        ["leave"] => leave(),
        _ => parent()?,
    }
    Ok(())
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn TlsAlloc() -> u32;
    fn TlsFree(index: u32) -> i32;
    fn FlsAlloc(callback: extern "system" fn(usize)) -> u32;
    fn FlsSetValue(index: u32, value: usize) -> i32;
}

/// The system calls it on exit, when no other threads remain.
extern "system" fn say_goodbye(index: usize) {
    // SAFETY: the slot is the one allocated for this.
    println!("ranura suelta: {}", unsafe { TlsFree(index as u32) });
}

/// Exits with other threads running and, on the way out, frees a slot of its memory.
fn leave() {
    for _ in 0..3 {
        thread::spawn(|| thread::sleep(Duration::from_secs(60)));
    }
    // So that they have started.
    thread::sleep(Duration::from_millis(200));
    // SAFETY: they are freshly allocated indices.
    unsafe { FlsSetValue(FlsAlloc(say_goodbye), TlsAlloc() as usize) };
}

fn child(arguments: &[&str]) -> io::Result<Command> {
    let mut command = Command::new(env::current_exe()?);
    command.args(arguments);
    Ok(command)
}

fn parent() -> io::Result<()> {
    let output = child(&["greet", "Ana", "José \"Pepe\"", ""])?
        .env("PRUEBA_HIJO", "sí")
        .output()?;
    println!("{:?}", output.status.code());
    println!("{:?}", String::from_utf8_lossy(&output.stdout));
    println!("{:?}", String::from_utf8_lossy(&output.stderr));

    let output = child(&["leave"])?.output()?;
    println!("al salir: {:?}", output.status.code());
    println!("{:?}", String::from_utf8_lossy(&output.stdout));

    let mut filter = child(&["repeat"])?
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut input = filter.stdin.take().unwrap();
    let mut answers = BufReader::new(filter.stdout.take().unwrap()).lines();
    for word in ["uno", "dos", "ñandú"] {
        writeln!(input, "{word}")?;
        println!("{word} → {:?}", answers.next().transpose()?);
    }
    drop(input);
    println!(
        "{:?} {}",
        answers.next().is_none(),
        filter.wait()?.success()
    );

    let output = child(&["flood"])?.output()?;
    let is_all = |bytes: &[u8], byte| bytes.len() == MANY && bytes.iter().all(|&b| b == byte);
    println!(
        "{} {}",
        is_all(&output.stdout, b's'),
        is_all(&output.stderr, b'e')
    );

    // The output of one is the input of another.
    let mut first = child(&["greet", "encadenado"])?
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let second = child(&["repeat"])?
        .stdin(first.stdout.take().unwrap())
        .output()?;
    println!("{:?}", String::from_utf8_lossy(&second.stdout));
    println!("{:?}", first.wait()?.code());

    let start = Instant::now();
    let mut slow = child(&["wait"])?.spawn()?;
    println!("{:?}", slow.try_wait()?);
    slow.kill()?;
    println!(
        "{:?} {}",
        slow.wait()?.code(),
        start.elapsed().as_secs() < 30
    );

    let (mut reader, mut writer) = io::pipe()?;
    let copy = writer.try_clone()?;
    let mut echo = child(&["greet", "por la canalización"])?
        .stdout(copy)
        .stderr(Stdio::null())
        .spawn()?;
    echo.wait()?;
    writer.write_all(b"fin")?;
    drop((writer, echo));
    let mut text = String::new();
    reader.read_to_string(&mut text)?;
    println!("{text:?}");

    let missing = Command::new("no-existe-este-programa").spawn();
    println!("{:?}", missing.err().map(|error| error.kind()));
    Ok(())
}
