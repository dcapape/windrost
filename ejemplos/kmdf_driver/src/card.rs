//! The other device that it drives: the `igb` of QEMU, which has several interrupts by message. There
//! is a `WDFINTERRUPT` for each one, and one more than it is given. What the registers are is in
//! `message_driver`.

use super::*;

/// One more than what its `.inf` lets it have.
const COUNT: usize = 4;

mod register {
    pub const MODE: usize = 0x1514;
    pub const RAISE: usize = 0x1520;
    pub const ALLOW: usize = 0x1524;
    pub const FORBID: usize = 0x1528;
    pub const AUTOMATIC: usize = 0x152C;
}

/// What the program reads.
#[repr(C)]
pub struct Report {
    wrong: AtomicU32,
    /// Those that are turned on.
    on: AtomicU32,
    arrived: [AtomicU32; COUNT],
    deferred: [AtomicU32; COUNT],
}

/// Which one it is, and whether it is by message.
unsafe fn which(interrupt: Handle) -> (u32, bool) {
    unsafe {
        let mut information = InterruptInfo {
            size: size_of::<InterruptInfo>() as u32,
            ..InterruptInfo::default()
        };
        WdfInterruptGetInfo(interrupt, &mut information);
        (information.message, information.is_message != 0)
    }
}

unsafe extern "win64" fn written(interrupt: Handle, message: u32) -> u8 {
    unsafe {
        let report = &own(WdfInterruptGetDevice(interrupt)).card;
        if which(interrupt) != (message, true) {
            report.wrong.fetch_add(1, SeqCst);
        }
        report.arrived[message as usize].fetch_add(1, SeqCst);
        WdfInterruptQueueDpcForIsr(interrupt);
    }
    1
}

unsafe extern "win64" fn deferred(interrupt: Handle, device: Handle) {
    unsafe {
        let (message, _) = which(interrupt);
        own(device).card.deferred[message as usize].fetch_add(1, SeqCst);
    }
}

unsafe extern "win64" fn enable(interrupt: Handle, device: Handle) -> i32 {
    unsafe {
        let own = own(device);
        own.card.on.fetch_add(1, SeqCst);
        own.write(register::ALLOW, 1 << which(interrupt).0);
    }
    SUCCESS
}

unsafe extern "win64" fn disable(interrupt: Handle, device: Handle) -> i32 {
    unsafe {
        let own = own(device);
        own.card.on.fetch_sub(1, SeqCst);
        own.write(register::FORBID, 1 << which(interrupt).0);
    }
    SUCCESS
}

/// Before its interrupts are turned on.
pub unsafe fn enter(own: &Own) {
    const SEVERAL: u32 = 0x10;
    unsafe {
        own.write(register::FORBID, u32::MAX);
        own.write(register::MODE, SEVERAL);
        own.write(register::AUTOMATIC, (1 << COUNT) - 1);
    }
}

pub unsafe fn furnish(device: Handle) -> i32 {
    unsafe {
        for _ in 0..COUNT {
            let config = InterruptConfig {
                service: written,
                dpc: deferred,
                enable,
                disable,
                ..INTERRUPT
            };
            let mut interrupt = null_mut();
            let status = WdfInterruptCreate(device, &config, null(), &mut interrupt);
            if status < 0 {
                return status;
            }
        }
        WdfDeviceCreateDeviceInterface(device, &INTERFACE, null())
    }
}

/// The card writes that message.
pub unsafe fn raise(own: &Own, request: Handle) -> i32 {
    unsafe {
        let mut buffer = null_mut();
        let status = WdfRequestRetrieveInputBuffer(request, 4, &mut buffer, null_mut());
        if status >= 0 {
            let message = buffer.cast::<u32>().read_unaligned();
            own.write(register::RAISE, 1 << (message & 0xF));
            WdfRequestComplete(request, SUCCESS);
        }
        status
    }
}
