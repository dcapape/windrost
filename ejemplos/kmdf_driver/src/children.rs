//! The driver is also that of a bus: it says that there are devices in its own, as many as the program
//! asks for, and each one answers with its number.

use crate::wdf::*;
use crate::{NOT_SUPPORTED, QUEUE, SUCCESS, text};
use core::ptr::{null, null_mut};

/// With what the programs open them.
static INTERFACE: Guid = (
    0x8C2B_1E5B,
    0x6D0F,
    0x4C37,
    [0x9E, 0x42, 0x5A, 0x77, 0x10, 0xC3, 0xE0, 0xD1],
);
/// `GUID_DEVCLASS_SYSTEM`.
static CLASS: Guid = (
    0x4D36_E97D,
    0xE325,
    0x11CE,
    [0xBF, 0xC1, 0x08, 0x00, 0x2B, 0xE1, 0x03, 0x18],
);
const ENGLISH: u32 = 0x409;

/// What tells them apart.
#[repr(C)]
struct Description {
    size: u32,
    number: u32,
}

impl Description {
    fn new(number: u32) -> Self {
        Self {
            size: size_of::<Self>() as u32,
            number,
        }
    }
}

static NUMBER: ContextType = ContextType {
    size: size_of::<ContextType>() as u32,
    name: c"Number".as_ptr().cast(),
    length: size_of::<u32>(),
    unique: &NUMBER,
    evaluate: 0,
};

pub unsafe fn prepare(init: Handle) {
    let config = ChildListConfig {
        size: size_of::<ChildListConfig>() as u32,
        id_size: size_of::<Description>() as u32,
        address_size: 0,
        create,
        others: [0; 9],
    };
    unsafe { WdfFdoInitSetDefaultChildListConfig(init, &config, null()) };
}

/// Zero, if it is there from now on.
pub unsafe fn add(device: Handle, number: u32) -> i32 {
    unsafe {
        let list = WdfFdoGetDefaultChildList(device);
        let description = Description::new(number);
        let id = (&raw const description).cast_mut().cast();
        WdfChildListAddOrUpdateChildDescriptionAsPresent(list, id, null_mut())
    }
}

pub unsafe fn remove(device: Handle, number: u32) -> i32 {
    unsafe {
        let list = WdfFdoGetDefaultChildList(device);
        let description = Description::new(number);
        let id = (&raw const description).cast_mut().cast();
        WdfChildListUpdateChildDescriptionAsMissing(list, id)
    }
}

/// How many there are, and the sum of their numbers.
pub unsafe fn count(device: Handle) -> [u32; 2] {
    const PRESENT: u32 = 1;
    unsafe {
        let list = WdfFdoGetDefaultChildList(device);
        let mut iterator = [0u64; 5];
        iterator[0] = size_of_val(&iterator) as u64 | u64::from(PRESENT) << 32;
        WdfChildListBeginIteration(list, iterator.as_mut_ptr().cast());
        let mut found = [0; 2];
        loop {
            let (mut child, mut description) = (null_mut(), Description::new(0));
            let mut info = RetrieveInfo {
                size: size_of::<RetrieveInfo>() as u32,
                id: (&raw mut description).cast(),
                address: null_mut(),
                status: 0,
                compare: 0,
            };
            let place = iterator.as_mut_ptr().cast();
            if WdfChildListRetrieveNextDevice(list, place, &mut child, &mut info) != SUCCESS {
                break;
            }
            let number = *WdfObjectGetTypedContextWorker(child, &NUMBER).cast::<u32>();
            if number == description.number && WdfPdoGetParent(child) == device {
                found[0] += 1;
                found[1] += number;
            }
        }
        WdfChildListEndIteration(list, iterator.as_mut_ptr().cast());
        found
    }
}

/// Of the numbers that are used here.
fn digit(number: u32) -> [u16; 1] {
    [b'0' as u16 + (number % 10) as u16]
}

fn text_of(units: &[u16]) -> Text {
    Text {
        length: size_of_val(units) as u16,
        maximum: size_of_val(units) as u16,
        buffer: units.as_ptr(),
    }
}

unsafe extern "win64" fn create(_: Handle, id: Handle, mut init: Handle) -> i32 {
    macro_rules! attempt {
        ($call:expr) => {
            let status = $call;
            if status < 0 {
                return status;
            }
        };
    }
    unsafe {
        let number = (*id.cast::<Description>()).number;
        // So that it is seen that one which cannot be created does not matter to the others.
        if number == 9 {
            return NOT_SUPPORTED;
        }
        let name = digit(number);
        let id = text!("WINDROST\\TestPort");
        attempt!(WdfPdoInitAssignDeviceID(init, &id));
        attempt!(WdfPdoInitAddHardwareID(init, &id));
        attempt!(WdfPdoInitAddHardwareID(init, &text!("WINDROST\\Test")));
        attempt!(WdfPdoInitAssignInstanceID(init, &text_of(&name)));
        let place = text!("In the educational device");
        attempt!(WdfPdoInitAddDeviceText(
            init,
            &text!("Test port"),
            &place,
            ENGLISH
        ));
        WdfPdoInitSetDefaultLocale(init, ENGLISH);
        attempt!(WdfPdoInitAssignRawDevice(init, &CLASS));
        let attributes = Attributes::new(null_mut(), &NUMBER);
        let mut device = null_mut();
        attempt!(WdfDeviceCreate(&mut init, &attributes, &mut device));
        *WdfObjectGetTypedContextWorker(device, &NUMBER).cast::<u32>() = number;
        let config = QueueConfig {
            dispatch: crate::ALL_AT_ONCE,
            is_default: 1,
            control: Some(control),
            limit: u32::MAX,
            ..QUEUE
        };
        attempt!(WdfIoQueueCreate(device, &config, null(), null_mut()));
        let link = text!("\\DosDevices\\windrost_port_0");
        let mut units = [0; 27];
        let length = usize::from(link.length) / 2;
        units[..length].copy_from_slice(core::slice::from_raw_parts(link.buffer, length));
        units[length - 1] = name[0];
        attempt!(WdfDeviceCreateSymbolicLink(
            device,
            &text_of(&units[..length])
        ));
        WdfDeviceCreateDeviceInterface(device, &INTERFACE, null())
    }
}

/// Whatever it is asked, it says its number.
unsafe extern "win64" fn control(queue: Handle, request: Handle, _: usize, _: usize, _: u32) {
    unsafe {
        let device = WdfIoQueueGetDevice(queue);
        let number = WdfObjectGetTypedContextWorker(device, &NUMBER).cast::<u32>();
        let status = crate::show(request, &*number);
        if status < 0 {
            WdfRequestComplete(request, status);
        }
    }
}
