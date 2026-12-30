//! What is kept of one time for another: whether the radio is on, and the paired devices with their
//! keys. As a list of numbers, which is what the kernel knows how to keep.

use crate::host::{Device, Key};
use crate::smp::Keys;
use crate::wire::{Reader, Write};
use alloc::vec::Vec;

const VERSION: u8 = 1;

pub fn write(is_on: bool, devices: &[Device]) -> Vec<u32> {
    let mut bytes = Vec::from([VERSION, is_on.into()]);
    for device in devices {
        let Some(key) = &device.key else { continue };
        let name = &device.name.as_bytes()[..device.name.len().min(248)];
        let services = &device.services[..device.services.len().min(255)];
        bytes = bytes
            .put([1])
            .put(device.address.to_le_bytes())
            .put([device.is_random.into()])
            .put(device.class.to_le_bytes())
            .put(device.appearance.to_le_bytes())
            .put([name.len() as u8])
            .put(name)
            .put([services.len() as u8]);
        for service in services {
            bytes.extend(service.to_le_bytes());
        }
        bytes = match key {
            Key::Classic { key, kind } => bytes.put([0]).put(key).put([*kind]),
            Key::Low(keys) => {
                let (is_random, address) = keys.address.unwrap_or_default();
                bytes
                    .put([1])
                    .put(keys.key.to_le_bytes())
                    .put(keys.name.0.to_le_bytes())
                    .put(keys.name.1.to_le_bytes())
                    .put([keys.identity.is_some().into()])
                    .put(keys.identity.unwrap_or(0).to_le_bytes())
                    .put([keys.address.is_some().into(), is_random.into()])
                    .put(address.to_le_bytes())
                    .put([keys.is_protected.into()])
            }
        };
    }
    bytes.push(0);
    let words = bytes.chunks(4).map(|chunk| {
        let mut word = [0; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        u32::from_le_bytes(word)
    });
    words.collect()
}

/// What can be read: from something broken, what comes before.
pub fn read(words: &[u32]) -> Option<(bool, Vec<Device>)> {
    let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    let mut reader = Reader(&bytes);
    if reader.u8()? != VERSION {
        return None;
    }
    let is_on = reader.u8()? != 0;
    let mut devices = Vec::new();
    while reader.u8() == Some(1)
        && let Some(device) = read_device(&mut reader)
    {
        devices.push(device);
    }
    Some((is_on, devices))
}

fn read_device(reader: &mut Reader) -> Option<Device> {
    let address = reader.u64()?;
    let mut device = Device {
        is_random: reader.u8()? != 0,
        class: reader.u32()?,
        appearance: reader.u16()?,
        ..Device::new(address, false)
    };
    let size = reader.u8()? as usize;
    device.name = crate::wire::name(reader.take(size)?);
    for _ in 0..reader.u8()? {
        device.services.push(reader.u16()?);
    }
    device.is_low = reader.u8()? != 0;
    device.key = Some(match device.is_low {
        false => Key::Classic {
            key: reader.array()?,
            kind: reader.u8()?,
        },
        true => {
            let key = reader.u128()?;
            let name = (reader.u16()?, reader.u64()?);
            let has_identity = reader.u8()? != 0;
            let identity = reader.u128()?;
            let (has_address, is_random) = (reader.u8()? != 0, reader.u8()? != 0);
            let address = reader.u64()?;
            Key::Low(Keys {
                key,
                name,
                identity: has_identity.then_some(identity),
                address: has_address.then_some((is_random, address)),
                is_protected: reader.u8()? != 0,
            })
        }
    });
    Some(device)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let mut keyboard = Device::new(0x1122_3344_5566, false);
        keyboard.name = "Teclado ñ".into();
        keyboard.class = 0x540;
        keyboard.services = [0x1124, 0x1200].into();
        keyboard.key = Some(Key::Classic {
            key: [7; 16],
            kind: 5,
        });
        let mut mouse = Device::new(0xC122_3344_5566, true);
        mouse.is_random = true;
        mouse.appearance = 0x3C2;
        let keys = Keys {
            key: 5 << 100,
            name: (3, 4),
            identity: Some(9),
            address: Some((true, 0xC122_3344_5566)),
            is_protected: true,
        };
        mouse.key = Some(Key::Low(keys));
        let devices = [keyboard, mouse];
        let words = write(true, &devices);
        assert_eq!(read(&words), Some((true, devices.into())));
        for size in 0..words.len() {
            let _ = read(&words[..size]);
        }
        // Those that are not paired are not kept.
        assert_eq!(
            read(&write(false, &[Device::new(1, false)])),
            Some((false, Vec::new()))
        );
        assert_eq!(read(&[9]), None);
    }
}
