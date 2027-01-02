//! What is seen on installing windrost: which disks there are and what they have, which one, and what is
//! lost. It is text, with the keyboard, in Spanish or in English. None is chosen beforehand, and
//! nothing is written until the word is typed. See `fs/installation.rs` for what is done then.

use crate::console::{self, Shared};
use crate::fs::installation::{self, Contents, Kind, Piece, Problem, Source, Step, Target};
use crate::keyboard::key;
use crate::{limine, power, println, scheduler, usb};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// Each text, in Spanish and in English.
type Both = [&'static str; 2];

struct Screen {
    language: usize,
}

const WORD: Both = ["BORRAR", "ERASE"];

/// It does not return: in the end, the computer is restarted or turned off.
pub fn run() -> ! {
    // The keyboard may be one of USB.
    let limit = scheduler::ticks() + 20 * scheduler::TICKS_PER_SECOND;
    while !usb::has_looked() && scheduler::ticks() < limit {
        scheduler::sleep_ms(100);
    }
    console::reset();
    Shared::MAIN.input.flush();
    println!("\n\n=== windrost {} ===\n", env!("CARGO_PKG_VERSION"));
    println!("  1  Español\n  2  English\n");
    let language = loop {
        match ask("1-2: ").as_str() {
            "1" => break 0,
            "2" => break 1,
            _ => {}
        }
    };
    let screen = Screen { language };
    let source = Source::new(limine::modules(), limine::kernel());
    if !source.is_whole() {
        screen.say([
            "Esta imagen no trae lo necesario para instalar windrost.",
            "This image does not have what it takes to install windrost.",
        ]);
        screen.end(power_off);
    }
    // Only once: each time, their controllers would be started anew.
    screen.say(["\nBuscando discos…", "\nLooking for disks…"]);
    let mut targets = installation::targets(&source);
    while !screen.choose(&mut targets, &source) {}
    screen.end(restart)
}

fn restart() {
    _ = power::shut_down(comun::nt::power::REBOOT);
}

fn power_off() {
    _ = power::shut_down(comun::nt::power::OFF);
}

/// A line, as it is typed. Escape leaves it empty.
fn ask(question: &str) -> String {
    const LONGEST: usize = 40;
    console::print(format_args!("{question}"));
    let mut typed = String::new();
    loop {
        let press = Shared::MAIN.input.next_press();
        match press.key {
            key::RETURN => break,
            key::ESCAPE => {
                typed.clear();
                break;
            }
            key::BACK => {
                if typed.pop().is_some() {
                    console::print(format_args!("\u{8} \u{8}"));
                }
            }
            _ => {
                let letter = char::from_u32(press.character.into());
                let letter = letter.filter(|letter| *letter >= ' ' && typed.len() < LONGEST);
                if let Some(letter) = letter {
                    typed.push(letter);
                    console::print(format_args!("{letter}"));
                }
            }
        }
    }
    println!("");
    typed.trim().into()
}

impl Screen {
    fn pick(&self, both: Both) -> &'static str {
        both[self.language]
    }

    fn say(&self, both: Both) {
        println!("{}", self.pick(both));
    }

    fn end(&self, action: fn()) -> ! {
        loop {
            action();
            // It could not be saved or turned off.
            scheduler::sleep_ms(1000);
        }
    }

    /// Shows the disks and does what is asked for. Returns whether something has been done, well or not:
    /// then, it has to be started again.
    fn choose(&self, targets: &mut Vec<Target>, source: &Source) -> bool {
        self.say([
            "\n--- Instalar windrost en un disco ---\n\
             Ocupará el disco entero. Todavía no se ha escrito nada en ninguno.\n",
            "\n--- Install windrost on a disk ---\n\
             It will take up the whole disk. Nothing has been written on any of them yet.\n",
        ]);
        for (number, target) in (1..).zip(targets.iter()) {
            self.show(number, target);
        }
        if targets.is_empty() {
            self.say([
                "No hay ningún disco SATA, NVMe, VirtIO ni IDE que windrost entienda.",
                "There is no SATA, NVMe, VirtIO or IDE disk that windrost understands.",
            ]);
        }
        self.say([
            "Los discos USB y los de bloques de 4096 bytes no salen en la lista.\n",
            "USB disks and those with 4096-byte blocks are not in the list.\n",
        ]);
        let answer = ask(self.pick([
            "Número del disco, o A para apagar: ",
            "Number of the disk, or O to turn off: ",
        ]));
        if answer.eq_ignore_ascii_case(self.pick(["A", "O"])) {
            self.end(power_off);
        }
        let chosen = answer.parse::<usize>().ok();
        let chosen = chosen.filter(|number| (1..=targets.len()).contains(number));
        let Some(number) = chosen else {
            return false;
        };
        match self.install(targets.remove(number - 1), source) {
            Ok(()) => true,
            Err(target) => {
                targets.insert(number - 1, target);
                false
            }
        }
    }

    fn show(&self, number: usize, target: &Target) {
        println!(
            "  {number}  {}: {}",
            installation::name(target),
            self.size(target.size)
        );
        for line in self.contents(target) {
            println!("       {line}");
        }
        if let Some(problem) = target.problem {
            println!("       {}", self.problem(problem));
        }
        println!("");
    }

    fn problem(&self, problem: Problem) -> String {
        match problem {
            Problem::TooLarge => self
                .pick([
                    "No vale: windrost no usa discos de más de 2 TB.",
                    "Not usable: windrost does not use disks over 2 TB.",
                ])
                .into(),
            Problem::TooSmall(needed) => {
                let text = self.pick([
                    "No vale: hacen falta al menos",
                    "Not usable: it needs at least",
                ]);
                format!("{text} {}.", self.size(needed))
            }
            Problem::RealComputer => self
                .pick([
                    "No se instala: por ahora, windrost solo se instala en máquinas virtuales.",
                    "Not installed: for now, windrost is only installed in virtual machines.",
                ])
                .into(),
        }
    }

    /// What a disk has, a line for each thing.
    fn contents(&self, target: &Target) -> Vec<String> {
        let one = |both: Both| alloc::vec![self.pick(both).to_string()];
        match &target.contents {
            Err(error) => {
                let text = self.pick(["No se puede leer: error", "It cannot be read: error"]);
                alloc::vec![format!("{text} {:#x}", error.0)]
            }
            Ok(Contents::Blank) => one(["Parece vacío", "It looks empty"]),
            Ok(Contents::Unknown) => one([
                "Sin particiones conocidas: puede tener datos",
                "No known partitions: it may have data",
            ]),
            Ok(Contents::Damaged) => one([
                "Tabla de particiones GPT dañada: puede tener datos",
                "Damaged GPT partition table: it may have data",
            ]),
            Ok(Contents::Unfinished) => one([
                "Instalación de windrost sin terminar: se puede repetir",
                "Unfinished installation of windrost: it can be done again",
            ]),
            Ok(Contents::Single(piece)) => alloc::vec![self.piece(piece)],
            Ok(Contents::Pieces(pieces)) if pieces.is_empty() => one([
                "Tabla de particiones sin ninguna partición",
                "Partition table without any partition",
            ]),
            Ok(Contents::Pieces(pieces)) => pieces.iter().map(|piece| self.piece(piece)).collect(),
        }
    }

    fn piece(&self, piece: &Piece) -> String {
        let kind = self.pick(match piece.kind {
            Kind::Windrost => ["windrost, con sus archivos", "windrost, with its files"],
            Kind::Ntfs => ["Windows o datos (NTFS)", "Windows or data (NTFS)"],
            Kind::Fat => ["Datos (FAT)", "Data (FAT)"],
            Kind::ExFat => ["Datos (exFAT)", "Data (exFAT)"],
            Kind::BitLocker => ["Cifrada con BitLocker", "Encrypted with BitLocker"],
            Kind::Linux => ["Linux", "Linux"],
            Kind::Btrfs => ["Linux o datos (Btrfs)", "Linux or data (Btrfs)"],
            Kind::Zfs => [
                "Linux, FreeBSD o datos (ZFS)",
                "Linux, FreeBSD or data (ZFS)",
            ],
            Kind::Start => ["Arranque EFI", "EFI boot"],
            Kind::Reserved => ["Reservada de Windows", "Reserved by Windows"],
            Kind::Unknown => ["Contenido desconocido", "Unknown contents"],
        });
        // It comes from the disk: only what can be seen.
        let name: String = piece.name.chars().filter(|c| !c.is_control()).collect();
        let name = match name.trim() {
            "" => String::new(),
            name => format!(", «{name}»"),
        };
        format!("- {kind}{name}: {}", self.size(piece.sectors * 512))
    }

    /// Gives the disk back if nothing has been done with it.
    fn install(&self, target: Target, source: &Source) -> Result<(), Target> {
        let name = installation::name(&target);
        if let Some(problem) = target.problem {
            println!("\n{name}\n{}", self.problem(problem));
            self.say(["Pulsa Intro para seguir.", "Press Enter to go on."]);
            self.wait_for_enter();
            return Err(target);
        }
        self.say([
            "\n¡ATENCIÓN! Se va a borrar entero este disco:",
            "\nWARNING! This whole disk is going to be erased:",
        ]);
        println!("\n  {name}: {}", self.size(target.size));
        self.say([
            "\nSe pierde para siempre todo lo que tiene:",
            "\nEverything on it is lost forever:",
        ]);
        for line in self.contents(&target) {
            println!("  {line}");
        }
        self.say([
            "\nEn los demás discos no se escribe nada.",
            "\nNothing is written on the other disks.",
        ]);
        let word = self.pick(WORD);
        let typed = ask(&match self.language {
            0 => format!("Escribe {word} para borrarlo e instalar windrost, o Intro para volver: "),
            _ => format!("Type {word} to erase it and install windrost, or Enter to go back: "),
        });
        let confirmation = target.confirm(&typed, word).inspect_err(|_| {
            self.say([
                "No se ha escrito nada en el disco.",
                "Nothing has been written on the disk.",
            ]);
        })?;
        println!("");
        let total = source.size().max(1);
        let mut shown = 0;
        let result = installation::install(confirmation, source, &mut |step| match step {
            Step::Erasing => self.say([
                "Borrando la tabla de particiones…",
                "Erasing the partition table…",
            ]),
            Step::Formatting => self.say(["Dando formato…", "Formatting…"]),
            Step::Copying(0) => self.say(["Copiando windrost…", "Copying windrost…"]),
            Step::Copying(done) => {
                let tenth = done * 10 / total;
                if tenth > shown {
                    shown = tenth;
                    println!("  {} %", tenth * 10);
                }
            }
            Step::Starting => self.say(["Preparando el arranque…", "Preparing the boot…"]),
            Step::Finishing => self.say([
                "Escribiendo la tabla de particiones…",
                "Writing the partition table…",
            ]),
        });
        match result {
            Ok(()) => {
                println!(
                    "\n[ok] {}",
                    self.pick(["windrost está instalado en", "windrost is installed on"])
                );
                println!("  {name}");
                self.say([
                    "\nQuita la ISO o la memoria USB y pulsa Intro para reiniciar.",
                    "\nTake out the ISO or the USB stick and press Enter to restart.",
                ]);
            }
            Err(error) => {
                println!(
                    "\n{} {:#x}",
                    self.pick(["ERROR al instalar:", "ERROR while installing:"]),
                    error.0
                );
                self.say([
                    "El disco ha quedado a medias y no arranca. Se puede repetir desde el principio.\n\
                     Pulsa Intro para reiniciar.",
                    "The disk has been left unfinished and does not start. It can be done again from the \
                     beginning.\nPress Enter to restart.",
                ]);
            }
        }
        self.wait_for_enter();
        Ok(())
    }

    fn wait_for_enter(&self) {
        while Shared::MAIN.input.next_press().key != key::RETURN {}
    }

    /// As the makers of disks count, which is what their boxes say.
    fn size(&self, bytes: u64) -> String {
        const MB: u64 = 1_000_000;
        let point = self.pick([",", "."]);
        match bytes / MB {
            mb @ 0..1000 => format!("{mb} MB"),
            mb => format!("{}{point}{} GB", mb / 1000, mb % 1000 / 100),
        }
    }
}
