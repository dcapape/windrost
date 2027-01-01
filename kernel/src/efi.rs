//! The variables that the firmware of the computer keeps, when it is UEFI. It is called where it is,
//! with the addresses that it had at boot: it is never told of others, because it only allows it
//! once and many do it badly. For that, it has a page table of its own.

use crate::arch::cpu::FpuState;
use crate::arch::{cpu, processor};
use crate::limine;
use crate::memory::{PAGE_SIZE, paging, phys_to_virt};
use crate::sync::Mutex;
use alloc::vec::Vec;
use comun::nt::Status;
use comun::trace::Guid;
use core::ffi::c_void;
use core::sync::atomic::{AtomicU64, Ordering};

type Result<T = ()> = core::result::Result<T, Status>;

/// `EFI_MEMORY_DESCRIPTOR`. The firmware says how long each one is, which can be more.
#[repr(C)]
#[derive(Clone, Copy)]
struct Region {
    kind: u32,
    physical: u64,
    virt: u64,
    pages: u64,
    attributes: u64,
}

/// Of a region that the firmware needs after boot.
const IS_RUNTIME: u64 = 1 << 63;
const DEVICES: [u32; 2] = [11, 12];
/// Of the smallest one that is known not to be a mistake.
const MOST_PAGES: u64 = (1 << 30) / PAGE_SIZE;

/// Its page table and its services, once they are known. Zero while they are not.
static ROOT: AtomicU64 = AtomicU64::new(0);
static SERVICES: AtomicU64 = AtomicU64::new(0);
/// It cannot be called twice at the same time.
static CALLING: Mutex<()> = Mutex::new(());

/// Where each service is, in `EFI_RUNTIME_SERVICES`.
const GET: u64 = 72;
const NEXT: u64 = 80;
const SET: u64 = 88;

/// Notes where it is. It has to be before the memory of the bootloader is used again.
pub fn init() -> core::result::Result<(), crate::memory::OutOfMemory> {
    /// `EFI_SYSTEM_TABLE_SIGNATURE` and `EFI_RUNTIME_SERVICES_SIGNATURE`.
    const TABLE: u64 = 0x5453_5953_2049_4249;
    const RUNTIME: u64 = 0x5652_4553_544E_5552;
    const RUNTIME_AT: usize = 88;
    let Some((table, (map, size, step))) = limine::efi_table().zip(limine::efi_map()) else {
        return Ok(());
    };
    if step < size_of::<Region>() {
        return Ok(());
    }
    let mut regions = Vec::new();
    for at in (0..size / step).map(|index| index * step) {
        // SAFETY: it is inside the map that the bootloader has copied.
        let region = unsafe { map.add(at).cast::<Region>().read_unaligned() };
        if region.attributes & IS_RUNTIME != 0 {
            regions.push(region);
        }
    }
    let is_there = |address: u64| {
        let is_in = |one: &Region| {
            address
                .checked_sub(one.physical)
                .is_some_and(|at| at < one.pages.saturating_mul(PAGE_SIZE))
        };
        regions.iter().any(is_in)
    };
    // SAFETY: the bootloader leaves the regions of the firmware mapped, and it is checked that both
    // tables are what they have to be.
    let services = unsafe {
        if table.cast::<u64>().read_unaligned() != TABLE {
            return Ok(());
        }
        let services = table.add(RUNTIME_AT).cast::<u64>().read_unaligned();
        if !is_there(services)
            || phys_to_virt::<u64>(services).read_unaligned() != RUNTIME
            || regions.iter().any(|one| one.pages > MOST_PAGES)
        {
            return Ok(());
        }
        services
    };
    let root = paging::new_root()?;
    for region in &regions {
        let flags = match DEVICES.contains(&region.kind) {
            true => paging::WRITE | paging::NO_CACHE | paging::NO_EXECUTE,
            false => paging::WRITE,
        };
        for page in 0..region.pages {
            let at = region.physical + page * PAGE_SIZE;
            if paging::translate(root, at).is_none() {
                paging::map(root, at, at, flags)?;
            }
        }
    }
    SERVICES.store(services, Ordering::Relaxed);
    ROOT.store(root, Ordering::Release);
    Ok(())
}

pub fn is_there() -> bool {
    ROOT.load(Ordering::Acquire) != 0
}

/// Calls a service, with its page table. Meanwhile nothing else runs in this processor.
fn call(service: u64, arguments: [u64; 5]) -> Result<u64> {
    type Service = unsafe extern "efiapi" fn(u64, u64, u64, u64, u64) -> u64;
    let root = ROOT.load(Ordering::Acquire);
    if root == 0 {
        return Err(Status::NOT_IMPLEMENTED);
    }
    let _guard = CALLING.lock();
    // It uses the registers of the program that asks for it.
    let registers = alloc::boxed::Box::new(FpuState::current());
    let interrupts = cpu::interrupts_enabled();
    cpu::disable_interrupts();
    let before = cpu::cr3();
    let [a, b, c, d, e] = arguments;
    // SAFETY: the table has the kernel and what the firmware needs, and what the arguments point
    // to is of the kernel. The one there was is put back before anything else can run.
    let answer = unsafe {
        FpuState::new().restore();
        processor::current().set_root(root);
        let place = (SERVICES.load(Ordering::Relaxed) + service) as *const *const c_void;
        let service: Service = core::mem::transmute(place.read());
        let answer = service(a, b, c, d, e);
        cpu::disable_interrupts();
        processor::current().set_root(before);
        answer
    };
    registers.restore();
    if interrupts {
        // SAFETY: they were on.
        unsafe { cpu::enable_interrupts() };
    }
    Ok(answer)
}

/// What an `EFI_STATUS` is in the kernel.
fn check(status: u64) -> Result {
    const ERROR: u64 = 1 << 63;
    if status & ERROR == 0 {
        return Ok(());
    }
    Err(match status & !ERROR {
        2 => Status::INVALID_PARAMETER,
        3 => Status::NOT_SUPPORTED,
        5 => Status::BUFFER_TOO_SMALL,
        8 => Status::MEDIA_WRITE_PROTECTED,
        9 => Status::INSUFFICIENT_RESOURCES,
        14 => Status::VARIABLE_NOT_FOUND,
        15 | 26 => Status::ACCESS_DENIED,
        _ => Status::UNSUCCESSFUL,
    })
}

fn terminated(name: &[u16]) -> Vec<u16> {
    name.iter().copied().chain([0]).collect()
}

/// What a variable has, and its attributes.
pub fn get(name: &[u16], guid: Guid) -> Result<(Vec<u8>, u32)> {
    const MOST: u64 = 1 << 20;
    let name = terminated(name);
    let mut data = alloc::vec![0_u8; 1024];
    loop {
        let (mut size, mut attributes) = (data.len() as u64, 0_u32);
        let status = call(
            GET,
            [
                name.as_ptr() as u64,
                &raw const guid as u64,
                &raw mut attributes as u64,
                &raw mut size as u64,
                data.as_mut_ptr() as u64,
            ],
        )?;
        match check(status) {
            Err(Status::BUFFER_TOO_SMALL) if size > data.len() as u64 && size <= MOST => {
                data.resize(size as usize, 0);
            }
            other => {
                other?;
                data.truncate(size as usize);
                return Ok((data, attributes));
            }
        }
    }
}

/// Without data, it is deleted.
pub fn set(name: &[u16], guid: Guid, data: &[u8], attributes: u32) -> Result {
    let name = terminated(name);
    check(call(
        SET,
        [
            name.as_ptr() as u64,
            &raw const guid as u64,
            attributes.into(),
            data.len() as u64,
            data.as_ptr() as u64,
        ],
    )?)
}

/// The names of all of them.
pub fn all() -> Result<Vec<(Vec<u16>, Guid)>> {
    /// In case the firmware never says that there are no more.
    const MOST: usize = 4096;
    const LONGEST: usize = 1024;
    let mut found = Vec::new();
    let (mut name, mut guid) = (alloc::vec![0_u16; LONGEST], Guid::default());
    while found.len() < MOST {
        let mut size = (LONGEST * 2) as u64;
        let status = call(
            NEXT,
            [
                &raw mut size as u64,
                name.as_mut_ptr() as u64,
                &raw mut guid as u64,
                0,
                0,
            ],
        )?;
        match check(status) {
            Err(Status::VARIABLE_NOT_FOUND) => break,
            other => other?,
        }
        let length = name.iter().position(|&unit| unit == 0);
        let length = length.ok_or(Status::UNSUCCESSFUL)?;
        found.push((name[..length].to_vec(), guid));
    }
    Ok(found)
}
