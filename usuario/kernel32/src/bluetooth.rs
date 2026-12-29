//! `bthprops.cpl` and `bluetoothapis`: Bluetooth. There is no driver for any radio, so there are no
//! devices either.

use crate::{Bool, error, fail};

const NO_MORE_ITEMS: u32 = 259;
/// `HRESULT` of `ERROR_INVALID_HANDLE`.
const E_HANDLE: i32 = 0x8007_0006_u32 as i32;

macro_rules! refuses {
    ($($error:expr => $result:ty { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> $result {
            fail($error);
            0
        }
    )*)* };
}

refuses! {
    // The searches, which give a handle.
    NO_MORE_ITEMS => u64 { BluetoothFindFirstRadio BluetoothFindFirstDevice }
    NO_MORE_ITEMS => Bool { BluetoothFindNextRadio BluetoothFindNextDevice }
    error::INVALID_HANDLE => Bool {
        BluetoothFindRadioClose BluetoothFindDeviceClose BluetoothUnregisterAuthentication
    }
    error::NOT_SUPPORTED => Bool {
        BluetoothEnableDiscovery BluetoothEnableIncomingConnections BluetoothIsConnectable
        BluetoothIsDiscoverable BluetoothIsVersionAvailable BluetoothSelectDevices
        BluetoothSelectDevicesFree BluetoothDisplayDeviceProperties BluetoothSdpEnumAttributes
    }
}

macro_rules! answers {
    ($($answer:expr => $result:ty { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> $result {
            $answer
        }
    )*)* };
}

answers! {
    error::INVALID_HANDLE => u32 { BluetoothGetRadioInfo }
    error::NOT_FOUND => u32 {
        BluetoothGetDeviceInfo BluetoothUpdateDeviceRecord BluetoothRemoveDevice
        BluetoothSetServiceState BluetoothEnumerateInstalledServices BluetoothAuthenticateDevice
        BluetoothAuthenticateDeviceEx BluetoothAuthenticateMultipleDevices
        BluetoothSendAuthenticationResponse BluetoothSendAuthenticationResponseEx
    }
    error::NOT_SUPPORTED => u32 {
        BluetoothRegisterForAuthentication BluetoothRegisterForAuthenticationEx
        BluetoothSetLocalServiceInfo
    }
    // The records come from the devices: whatever is brought here is not one.
    error::INVALID_PARAMETER => u32 {
        BluetoothSdpGetElementData BluetoothSdpGetContainerElementData
        BluetoothSdpGetAttributeValue BluetoothSdpGetString
    }
    E_HANDLE => i32 {
        BluetoothGATTGetServices BluetoothGATTGetIncludedServices
        BluetoothGATTGetCharacteristics BluetoothGATTGetCharacteristicValue
        BluetoothGATTSetCharacteristicValue BluetoothGATTGetDescriptors
        BluetoothGATTGetDescriptorValue BluetoothGATTSetDescriptorValue
        BluetoothGATTRegisterEvent BluetoothGATTUnregisterEvent
        BluetoothGATTBeginReliableWrite BluetoothGATTEndReliableWrite
        BluetoothGATTAbortReliableWrite
    }
}
