//! What the drivers of devices do with what is below them, which is the bus. It is shared with
//! `message_driver`.

use crate::ntoskrnl::*;
use core::ffi::c_void;
use core::ptr::{null, null_mut};

#[link(name = "ntoskrnl.exe", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "win64" {
    pub fn IoAttachDeviceToDeviceStack(source: *mut Device, target: *mut Device) -> *mut Device;
    pub fn IoDetachDevice(target: *mut Device);
    pub fn IoRegisterDeviceInterface(
        device: *mut Device,
        class: *const Guid,
        rest: *const UnicodeString,
        name: *mut UnicodeString,
    ) -> i32;
    pub fn IoSetDeviceInterfaceState(name: *mut UnicodeString, on: u8) -> i32;
    pub fn RtlFreeUnicodeString(text: *mut UnicodeString);
    fn IoBuildSynchronousFsdRequest(
        major: u32,
        device: *mut Device,
        buffer: *mut c_void,
        size: u32,
        offset: *const i64,
        event: *mut Event,
        status: *mut IoStatus,
    ) -> *mut Irp;
    pub fn MmMapIoSpace(address: u64, size: usize, cache: u32) -> *mut u8;
    pub fn MmUnmapIoSpace(address: *mut u8, size: usize);
    fn PoStartNextPowerIrp(irp: *mut Irp);
    fn PoCallDriver(device: *mut Device, irp: *mut Irp) -> i32;
}

pub type Guid = [u8; 16];

/// What follows what `test_driver` knows of an `IO_STACK_LOCATION`.
#[repr(C)]
struct WholeStack {
    stack: Stack,
    device: *mut Device,
    file: u64,
    completion: Option<unsafe extern "win64" fn(*mut Device, *mut Irp, *mut c_void) -> i32>,
    context: *mut c_void,
}

/// `CM_PARTIAL_RESOURCE_DESCRIPTOR`.
#[repr(C, packed(4))]
#[derive(Clone, Copy)]
pub struct Given {
    pub kind: u8,
    pub sharing: u8,
    pub flags: u16,
    pub first: u64,
    pub second: u64,
}

impl Given {
    pub const INTERRUPT: u8 = 2;
    pub const MEMORY: u8 = 3;

    /// Those of a `CM_RESOURCE_LIST`.
    pub unsafe fn all<'a>(list: *const u32) -> &'a [Self] {
        unsafe { core::slice::from_raw_parts(list.add(5).cast(), *list.add(4) as usize) }
    }

    /// `CM_RESOURCE_INTERRUPT_MESSAGE`, if it is an interrupt.
    pub fn is_message(&self) -> bool {
        self.kind == Self::INTERRUPT && self.flags & 2 != 0
    }
}

core::arch::global_asm!(".globl rust_eh_personality", "rust_eh_personality:", "ud2",);

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: it stops the system.
    unsafe { KeBugCheckEx(0xE2, 0, 0, 0, 0) };
    loop {}
}

pub unsafe fn finish(irp: *mut Irp, status: i32, information: u64) -> i32 {
    unsafe {
        (*irp).status = status;
        (*irp).information = information;
        IofCompleteRequest(irp, 0);
    }
    status
}

/// Gives it to those below as it is: `IoSkipCurrentIrpStackLocation`.
pub unsafe fn pass(below: *mut Device, irp: *mut Irp) -> i32 {
    unsafe {
        skip(irp);
        IofCallDriver(below, irp)
    }
}

unsafe fn skip(irp: *mut Irp) {
    unsafe {
        (*irp).modes[3] += 1;
        (*irp).stack = (*irp).stack.cast::<WholeStack>().add(1).cast();
    }
}

/// The same, with one of `IRP_MJ_POWER`.
pub unsafe fn pass_power(below: *mut Device, irp: *mut Irp) -> i32 {
    unsafe {
        PoStartNextPowerIrp(irp);
        skip(irp);
        PoCallDriver(below, irp)
    }
}

unsafe extern "win64" fn arrived(_: *mut Device, _: *mut Irp, event: *mut c_void) -> i32 {
    const MORE_PROCESSING_REQUIRED: i32 = 0xC000_0016_u32 as i32;
    unsafe { KeSetEvent(event.cast(), 0, 0) };
    MORE_PROCESSING_REQUIRED
}

/// Gives it to those below, and waits until they end.
pub unsafe fn forward(below: *mut Device, irp: *mut Irp) -> i32 {
    const ALWAYS: u8 = 0xE0;
    unsafe {
        let mut event = Event([0; 3]);
        KeInitializeEvent(&mut event, 0, 0);
        // `IoCopyCurrentIrpStackLocationToNext` and `IoSetCompletionRoutine`.
        let current = (*irp).stack.cast::<WholeStack>();
        let next = current.sub(1);
        next.copy_from_nonoverlapping(current, 1);
        (*next).stack.control = ALWAYS;
        (*next).completion = Some(arrived);
        (*next).context = (&raw mut event).cast();
        if IofCallDriver(below, irp) == PENDING {
            KeWaitForSingleObject((&raw mut event).cast(), 0, 0, 0, null());
        }
        (*irp).status
    }
}

/// Asks the bus for an interface, of the version 1. Whether it has it.
pub unsafe fn query_interface(below: *mut Device, kind: &Guid, target: &mut [u64]) -> bool {
    const PNP: u32 = 27;
    const QUERY_INTERFACE: u8 = 8;
    const NOT_SUPPORTED: i32 = 0xC000_00BB_u32 as i32;
    unsafe {
        let mut event = Event([0; 3]);
        KeInitializeEvent(&mut event, 0, 0);
        let mut status = IoStatus::default();
        let none = null_mut();
        let irp =
            IoBuildSynchronousFsdRequest(PNP, below, none, 0, null(), &mut event, &mut status);
        if irp.is_null() {
            return false;
        }
        let stack = (*irp).stack.cast::<WholeStack>().sub(1);
        (*stack).stack.minor = QUERY_INTERFACE;
        let size = size_of_val(target) as u64;
        let place = target.as_mut_ptr() as u64;
        (*stack).stack.parameters = [kind.as_ptr() as u64, size | 1 << 16, place, 0];
        (*irp).status = NOT_SUPPORTED;
        if IofCallDriver(below, irp) == PENDING {
            KeWaitForSingleObject((&raw mut event).cast(), 0, 0, 0, null());
        }
        status.status >= 0
    }
}
