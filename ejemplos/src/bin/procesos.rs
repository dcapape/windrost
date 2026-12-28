//! Procesos hijos y canalizaciones con la biblioteca estándar de Rust. El resultado
//! debe ser el mismo en Windows y en mi-os.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, thread};

const MANY: usize = 300_000;

fn main() -> io::Result<()> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["saluda", ref names @ ..] => {
            println!("hola, {}", names.join(" y "));
            eprintln!("variable: {:?}", env::var("PRUEBA_HIJO"));
            std::process::exit(5);
        }
        ["repite"] => {
            for line in io::stdin().lock().lines() {
                println!("<{}>", line?.to_uppercase());
            }
        }
        ["mucho"] => {
            // Más de lo que cabe en una canalización, y por las dos a la vez.
            let writer = thread::spawn(|| io::stderr().write_all(&vec![b'e'; MANY]));
            io::stdout().write_all(&vec![b's'; MANY])?;
            writer.join().unwrap()?;
        }
        ["espera"] => thread::sleep(Duration::from_secs(60)),
        ["sale"] => leave(),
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

/// Lo llama el sistema al salir, cuando ya no quedan más hilos.
extern "system" fn say_goodbye(index: usize) {
    // SAFETY: la ranura es la que se reservó para esto.
    println!("ranura suelta: {}", unsafe { TlsFree(index as u32) });
}

/// Sale con otros hilos en marcha y, al despedirse, suelta una ranura de su memoria.
fn leave() {
    for _ in 0..3 {
        thread::spawn(|| thread::sleep(Duration::from_secs(60)));
    }
    // Para que hayan empezado.
    thread::sleep(Duration::from_millis(200));
    // SAFETY: son índices recién reservados.
    unsafe { FlsSetValue(FlsAlloc(say_goodbye), TlsAlloc() as usize) };
}

fn child(arguments: &[&str]) -> io::Result<Command> {
    let mut command = Command::new(env::current_exe()?);
    command.args(arguments);
    Ok(command)
}

fn parent() -> io::Result<()> {
    let output = child(&["saluda", "Ana", "José \"Pepe\"", ""])?
        .env("PRUEBA_HIJO", "sí")
        .output()?;
    println!("{:?}", output.status.code());
    println!("{:?}", String::from_utf8_lossy(&output.stdout));
    println!("{:?}", String::from_utf8_lossy(&output.stderr));

    let output = child(&["sale"])?.output()?;
    println!("al salir: {:?}", output.status.code());
    println!("{:?}", String::from_utf8_lossy(&output.stdout));

    let mut filter = child(&["repite"])?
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

    let output = child(&["mucho"])?.output()?;
    let is_all = |bytes: &[u8], byte| bytes.len() == MANY && bytes.iter().all(|&b| b == byte);
    println!(
        "{} {}",
        is_all(&output.stdout, b's'),
        is_all(&output.stderr, b'e')
    );

    // La salida de uno es la entrada de otro.
    let mut first = child(&["saluda", "encadenado"])?
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let second = child(&["repite"])?
        .stdin(first.stdout.take().unwrap())
        .output()?;
    println!("{:?}", String::from_utf8_lossy(&second.stdout));
    println!("{:?}", first.wait()?.code());

    let start = Instant::now();
    let mut slow = child(&["espera"])?.spawn()?;
    println!("{:?}", slow.try_wait()?);
    slow.kill()?;
    println!(
        "{:?} {}",
        slow.wait()?.code(),
        start.elapsed().as_secs() < 30
    );

    let (mut reader, mut writer) = io::pipe()?;
    let copy = writer.try_clone()?;
    let mut echo = child(&["saluda", "por la canalización"])?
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
