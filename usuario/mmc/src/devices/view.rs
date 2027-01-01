//! What the tree shows in each of its views.

use super::icons;
use super::model::{self, Device, Guid, Resource};
use super::words;
use ordenes::either;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum View {
    Types,
    Connections,
    ResourceTypes,
    ResourceConnections,
}

/// A line of the tree. Each one goes after the one that contains it.
#[derive(Clone, PartialEq, Debug)]
pub struct Line {
    pub depth: usize,
    /// What it is recognized by when they change.
    pub key: String,
    pub text: String,
    pub image: i32,
    pub device: Option<String>,
    /// Whether what is inside is seen the first time.
    pub is_open: bool,
}

/// What each class is called, which is asked for only once.
#[derive(Default)]
pub struct Classes {
    known: Vec<(Option<Guid>, String, i32)>,
    shown: Option<Vec<Guid>>,
}

impl Classes {
    pub fn read() -> Self {
        Self {
            known: Vec::new(),
            shown: model::shown_classes(),
        }
    }

    fn get(&mut self, class: Option<Guid>) -> (&str, i32) {
        let at = self.known.iter().position(|one| one.0 == class);
        let at = at.unwrap_or_else(|| {
            let class = class.as_ref();
            let (words, name) = (model::class_words(class), model::class_name(class));
            let image = icons::of_class(&name);
            self.known.push((class.copied(), words, image));
            self.known.len() - 1
        });
        let (_, words, image) = &self.known[at];
        (words, *image)
    }

    pub fn words(&mut self, class: Option<Guid>) -> String {
        self.get(class).0.to_owned()
    }

    /// The image of a device, with how it is.
    pub fn image(&mut self, device: &Device) -> i32 {
        let image = self.get(device.class).1;
        image
            + match () {
                _ if !device.is_present => icons::HIDDEN,
                _ if device.is_disabled() => icons::DISABLED,
                _ if device.is_wrong() => icons::WRONG,
                _ => icons::NORMAL,
            }
    }

    /// Whether it is only seen if the hidden ones are asked for.
    fn is_hidden(&self, device: &Device) -> bool {
        let is_shown = |class: Guid| {
            let shown = self.shown.as_ref();
            shown.is_none_or(|shown| shown.contains(&class))
        };
        device.is_hidden() || !device.class.is_none_or(is_shown)
    }
}

/// So that they are in the same order whatever the capital letters are.
fn order(text: &str) -> String {
    let plain = |c: char| match c {
        'á' => 'a',
        'é' => 'e',
        'í' => 'i',
        'ó' => 'o',
        'ú' | 'ü' => 'u',
        c => c,
    };
    text.to_lowercase().chars().map(plain).collect()
}

fn of_device(device: &Device, classes: &mut Classes, depth: usize, text: String) -> Line {
    Line {
        depth,
        key: device.id.clone(),
        text,
        image: classes.image(device),
        device: Some(device.id.clone()),
        is_open: false,
    }
}

/// `computer`: how it is called, which goes on top of everything.
pub fn lines(
    view: View,
    all: &[Device],
    computer: &str,
    has_hidden: bool,
    classes: &mut Classes,
) -> Vec<Line> {
    let mut lines = vec![Line {
        depth: 0,
        key: String::new(),
        text: computer.into(),
        image: icons::of_class("Computer"),
        device: None,
        is_open: true,
    }];
    let seen = all
        .iter()
        .filter(|one| has_hidden || !classes.is_hidden(one));
    let seen: Vec<&Device> = seen.collect();
    match view {
        View::Types => by_type(&seen, classes, &mut lines),
        View::Connections => by_connection(&seen, classes, &mut lines),
        View::ResourceTypes => by_resource(&seen, false, classes, &mut lines),
        View::ResourceConnections => by_resource(&seen, true, classes, &mut lines),
    }
    lines
}

fn by_type(all: &[&Device], classes: &mut Classes, lines: &mut Vec<Line>) {
    let mut groups: Vec<(String, Option<Guid>, Vec<&Device>)> = Vec::new();
    for device in all {
        // Two classes may be called the same, but only those without one are together.
        match groups.iter_mut().find(|one| one.1 == device.class) {
            Some(group) => group.2.push(device),
            None => groups.push((classes.words(device.class), device.class, vec![device])),
        }
    }
    groups.sort_by_key(|one| order(&one.0));
    for (words, class, mut devices) in groups {
        devices.sort_by_key(|one| order(&one.name));
        lines.push(Line {
            depth: 1,
            key: format!("class {}", class.as_ref().map_or(String::new(), words::id)),
            text: words,
            image: classes.get(class).1,
            device: None,
            is_open: devices.iter().any(|one| one.is_wrong()),
        });
        for device in devices {
            lines.push(of_device(device, classes, 2, device.name.clone()));
        }
    }
}

fn by_connection(all: &[&Device], classes: &mut Classes, lines: &mut Vec<Line>) {
    let is_there: HashSet<String> = all.iter().map(|one| one.id.to_uppercase()).collect();
    let mut below: HashMap<String, Vec<&Device>> = HashMap::new();
    for device in all {
        let parent = device.parent.to_uppercase();
        // One that hangs from what is not shown is under the computer.
        let parent = match is_there.contains(&parent) && parent != device.id.to_uppercase() {
            true => parent,
            false => String::new(),
        };
        below.entry(parent).or_default().push(device);
    }
    for devices in below.values_mut() {
        devices.sort_by_key(|one| order(&one.name));
    }
    fn add(
        parent: &str,
        depth: usize,
        below: &mut HashMap<String, Vec<&Device>>,
        classes: &mut Classes,
        lines: &mut Vec<Line>,
    ) -> bool {
        let mut is_wrong = false;
        // They are taken out, so that a circle ends.
        for device in below.remove(parent).unwrap_or_default() {
            let at = lines.len();
            lines.push(of_device(device, classes, depth, device.name.clone()));
            let has_wrong = add(&device.id.to_uppercase(), depth + 1, below, classes, lines);
            lines[at].is_open = has_wrong;
            is_wrong |= has_wrong || device.is_wrong();
        }
        is_wrong
    }
    add("", 1, &mut below, classes, lines);
}

/// `is_inside`: those whose range is in that of another one go inside it.
fn by_resource(all: &[&Device], is_inside: bool, classes: &mut Classes, lines: &mut Vec<Line>) {
    let groups = [
        either!(
            "Acceso directo a memoria (DMA)",
            "Direct memory access (DMA)"
        ),
        either!("Entrada/salida (E/S)", "Input/output (IO)"),
        either!("Memoria", "Memory"),
        either!("Solicitud de interrupción (IRQ)", "Interrupt request (IRQ)"),
    ];
    let mut found: [Vec<(Resource, &Device)>; 4] = Default::default();
    for device in all.iter().filter(|one| one.is_present) {
        for resource in model::resources(&device.id) {
            let group = match resource {
                Resource::Dma(_) => 0,
                Resource::Ports(..) => 1,
                Resource::Memory(..) => 2,
                Resource::Line(_) => 3,
            };
            found[group].push((resource, device));
        }
    }
    for (words, mut found) in groups.into_iter().zip(found) {
        if found.is_empty() {
            continue;
        }
        lines.push(Line {
            depth: 1,
            key: format!("resource {words}"),
            text: words.into(),
            image: icons::of_class("Resources"),
            device: None,
            is_open: false,
        });
        // The widest one goes first, because the others are inside it.
        found.sort_by_key(|(resource, device)| {
            let (first, last) = range(resource);
            (first, u64::MAX - last, order(&device.name))
        });
        let mut around: Vec<(u64, u64)> = Vec::new();
        for (resource, device) in found {
            let (first, last) = range(&resource);
            if is_inside {
                while around.last().is_some_and(|&(_, end)| last > end) {
                    around.pop();
                }
            }
            let text = match resource {
                Resource::Line(line) => {
                    let bus = match device.id.starts_with("PCI\\") {
                        true => "PCI",
                        false => "ISA",
                    };
                    format!("({bus}) 0x{line:08X} ({:02})  {}", line as i32, device.name)
                }
                Resource::Dma(_) => format!("{}  {}", words::resource(&resource), device.name),
                _ => format!("[{first:016X} - {last:016X}]  {}", device.name),
            };
            let mut line = of_device(device, classes, 2 + around.len(), text);
            line.key = format!("{resource:?} {}", device.id);
            lines.push(line);
            // The lines are shared, but none is inside another.
            if is_inside && first != last {
                around.push((first, last));
            }
        }
    }
}

fn range(resource: &Resource) -> (u64, u64) {
    match *resource {
        Resource::Ports(first, last) | Resource::Memory(first, last) => (first, last),
        Resource::Line(number) | Resource::Dma(number) => (number.into(), number.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str, parent: &str, name: &str, problem: u32) -> Device {
        Device {
            id: id.into(),
            parent: parent.into(),
            name: name.into(),
            class: None,
            status: 0,
            problem,
            is_present: true,
        }
    }

    fn shown(lines: &[Line]) -> Vec<(usize, &str, bool)> {
        let lines = lines.iter();
        lines
            .map(|one| (one.depth, one.text.as_str(), one.is_open))
            .collect()
    }

    #[test]
    fn connections() {
        let all = [
            device("B", "a", "Ánade", 28),
            device("C", "A", "banco", 0),
            device("A", "ROOT", "Padre", 0),
            device("D", "FUERA", "ajeno", 0),
        ];
        let all: Vec<&Device> = all.iter().collect();
        let mut lines = Vec::new();
        by_connection(&all, &mut Classes::default(), &mut lines);
        let expected = [
            (1, "ajeno", false),
            (1, "Padre", true),
            (2, "Ánade", false),
            (2, "banco", false),
        ];
        assert_eq!(shown(&lines), expected);
    }

    #[test]
    fn circles_end() {
        let all = [device("A", "B", "uno", 0), device("B", "A", "dos", 0)];
        let all: Vec<&Device> = all.iter().collect();
        by_connection(&all, &mut Classes::default(), &mut Vec::new());
    }
}
