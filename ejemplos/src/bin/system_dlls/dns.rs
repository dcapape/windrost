//! `dnsapi`: records of any kind.

use crate::{check, read, wide};
use std::process::Command;
use std::ptr::{null, null_mut};

/// `DNS_RECORDW`, with the start of the data.
#[repr(C)]
struct Record {
    next: *const Record,
    name: *const u16,
    kind: u16,
    length: u16,
    flags: u32,
    seconds: u32,
    reserved: u32,
    data: [u64; 5],
}

#[link(name = "dnsapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn DnsQuery_W(
        name: *const u16,
        kind: u16,
        options: u32,
        servers: u64,
        records: *mut *const Record,
        reserved: u64,
    ) -> u32;
    fn DnsFree(data: *const Record, kind: u32);
    fn DnsQueryConfig(
        what: u32,
        flags: u32,
        adapter: *const u16,
        reserved: u64,
        target: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn DnsFlushResolverCache() -> i32;
}

const ADDRESS: u16 = 1;
const SERVER: u16 = 2;
const AUTHORITY: u16 = 6;
const MAIL: u16 = 15;
const TEXT: u16 = 16;

/// Hands over the records of an answer.
unsafe fn ask<T>(name: &str, kind: u16, look: impl Fn(&[&Record]) -> T) -> (u32, T) {
    unsafe {
        let name = wide(name);
        let mut first = null();
        let status = DnsQuery_W(name.as_ptr(), kind, 0, 0, &mut first, 0);
        let records: Vec<&Record> =
            std::iter::successors(first.as_ref(), |record| record.next.as_ref()).collect();
        let result = look(&records);
        DnsFree(first, 1);
        (status, result)
    }
}

pub unsafe fn run() {
    unsafe {
        let look = |records: &[&Record]| records.iter().map(|one| one.data[0] as u32).collect();
        let found: (u32, Vec<u32>) = ask("localhost", ADDRESS, look);
        check("este equipo por DNS", found, (0, vec![0x0100_007F]));
        check(
            "nombre que no vale",
            ask("a..b", ADDRESS, |all| all.len()),
            (123, 0),
        );
        let mut size = 0;
        let status = DnsQueryConfig(12, 0, null(), 0, null_mut(), &mut size);
        check("tamaño del nombre del equipo", (status, size), (0, 18));
        let mut name = [0u16; 9];
        let status = DnsQueryConfig(12, 0, null(), 0, name.as_mut_ptr().cast(), &mut size);
        check(
            "nombre del equipo",
            (status, read(name.as_ptr())),
            (0, "windrost".into()),
        );
        check("olvidar las respuestas", DnsFlushResolverCache(), 1);
        let flush = Command::new("ipconfig").arg("/flushdns").output().unwrap();
        print!("{}", String::from_utf8_lossy(&flush.stdout));
        check("ipconfig /flushdns", flush.status.code(), Some(0));
    }
}

/// With the servers of the network.
pub unsafe fn online() {
    unsafe {
        // How many there are, and room for some more than the two of a network.
        let mut servers = [0u32; 8];
        let mut size = 32;
        let status = DnsQueryConfig(6, 0, null(), 0, servers.as_mut_ptr().cast(), &mut size);
        check(
            "servidor de DNS",
            (status, servers[0] > 0, servers[1] != 0),
            (0, true, true),
        );

        let look = |records: &[&Record]| {
            let mut found = records.iter().filter(|one| one.kind == ADDRESS);
            found
                .next()
                .map(|one| (one.length, one.flags & 0x1F, one.data[0] != 0))
        };
        check(
            "dirección",
            ask("wikipedia.org", ADDRESS, look),
            (0, Some((4, 9, true))),
        );

        let look = |records: &[&Record]| {
            records.iter().filter(|one| one.kind == SERVER).all(|one| {
                let name = read(one.data[0] as *const u16);
                println!("servidor de {}: {name}", read(one.name));
                name.contains('.')
            }) && !records.is_empty()
        };
        check(
            "servidores de un dominio",
            ask("wikipedia.org", SERVER, look),
            (0, true),
        );

        let look = |records: &[&Record]| {
            let one = records.iter().find(|one| one.kind == AUTHORITY)?;
            let (primary, serial) = (read(one.data[0] as *const u16), one.data[2] as u32);
            println!("quién manda: {primary}, versión {serial}");
            Some(primary.contains('.') && serial != 0)
        };
        check(
            "quién manda en un dominio",
            ask("wikipedia.org", AUTHORITY, look),
            (0, Some(true)),
        );

        let look = |records: &[&Record]| {
            let one = records.iter().find(|one| one.kind == MAIL)?;
            let server = read(one.data[0] as *const u16);
            println!("correo: {server}, preferencia {}", one.data[1] as u16);
            Some(server.contains("google"))
        };
        check(
            "correo de un dominio",
            ask("gmail.com", MAIL, look),
            (0, Some(true)),
        );

        // They do not fit in a packet: they are asked for over a connection.
        let look = |records: &[&Record]| {
            let texts = records.iter().filter(|one| one.kind == TEXT);
            let texts: Vec<String> = texts
                .map(|one| {
                    let pieces = &raw const one.data[1] as *const *const u16;
                    (0..one.data[0] as usize)
                        .map(|at| read(*pieces.add(at)))
                        .collect()
                })
                .collect();
            println!(
                "textos: {}, de {} letras",
                texts.len(),
                texts.concat().len()
            );
            texts.iter().any(|text| text.starts_with("v=spf1")) && texts.concat().len() > 512
        };
        check(
            "textos de un dominio",
            ask("google.com", TEXT, look),
            (0, true),
        );

        let missing = ask("no-existe-1234.wikipedia.org", ADDRESS, |all| all.len());
        check("dominio que no hay", missing, (9003, 0));
    }
}
