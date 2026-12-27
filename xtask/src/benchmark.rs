//! `cargo xtask medir`: arranca varias veces una máquina temporal que mide lo rápido que
//! va mi-os, y resume lo que sale. El equipo suele estar haciendo otras cosas, así que
//! interesan el valor central y cuánto varían.

use crate::{
    Result, SCENARIOS, Scenario, TEST_MEMORY_MEGABYTES, build_all, read, root, run_temporary,
    wait_output,
};
use std::fs;

pub const NAME: &str = "medidas";
const TIMES: usize = 3;

/// Nombre, unidad y los valores de cada vez.
type Measure = (String, String, Vec<u64>);

fn add(log: &str, measures: &mut Vec<Measure>) {
    let lines = log.lines().filter_map(|line| line.strip_prefix("medida: "));
    for (name, value) in lines.filter_map(|line| line.rsplit_once(": ")) {
        let Some((value, unit)) = value.split_once(' ') else {
            continue;
        };
        let Ok(value) = value.parse() else { continue };
        match measures.iter_mut().find(|(known, ..)| known == name) {
            Some((.., values)) => values.push(value),
            None => measures.push((name.into(), unit.into(), vec![value])),
        }
    }
}

pub fn run(arguments: &[&str]) -> Result {
    let times = match arguments {
        [] => TIMES,
        [times] => times.parse()?,
        _ => return Err("solo se puede indicar cuántas veces".into()),
    };
    let build = build_all()?;
    let folder = root().join("target/medidas");
    fs::create_dir_all(&folder)?;
    let scenario = SCENARIOS.iter().find(|s| s.name == "bios-disco");
    let scenario = Scenario {
        name: NAME,
        command_line: "prueba=rendimiento",
        expected: &["[ok] medidas completadas"],
        ..*scenario.ok_or("falta el escenario")?
    };
    let mut measures = Vec::new();
    for _ in 0..times {
        run_temporary(
            &scenario,
            &build,
            &folder,
            TEST_MEMORY_MEGABYTES,
            None,
            |vm| wait_output(vm, &scenario),
        )?;
        let log = read(&folder.join(format!("{NAME}.log")))?;
        add(&String::from_utf8_lossy(&log), &mut measures);
    }
    println!("{:38} {:>9}  de menor a mayor", "medida", "central");
    for (name, unit, mut values) in measures {
        values.sort_unstable();
        let middle = values[values.len() / 2];
        println!("{name:38} {middle:>9}  {values:?} {unit}");
    }
    Ok(())
}
