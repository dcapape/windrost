//! `uiautomationcore`: contar a un lector de pantalla lo que hay en la ventana. mi-os no
//! tiene ninguno, así que nadie escucha.

const S_OK: i32 = 0;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;

/// El número de una propiedad por su GUID. Cero: no se conoce.
#[unsafe(no_mangle)]
pub extern "system" fn UiaLookupId(_kind: i32, _guid: u64) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn UiaReturnRawElementProvider(
    _window: u64,
    _first: u64,
    _second: u64,
    _provider: u64,
) -> isize {
    0
}

macro_rules! no_objects {
    ($($name:ident($($argument:ident),*))*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name($($argument: u64,)* target: *mut u64) -> i32 {
            unsafe { *target = 0 };
            E_NOTIMPL
        }
    )* };
}

no_objects! {
    UiaHostProviderFromHwnd(_window)
    UiaGetReservedNotSupportedValue()
    UiaGetReservedMixedAttributeValue()
}

/// Avisos que no recoge nadie.
macro_rules! unheard {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            S_OK
        }
    )* };
}

unheard! {
    UiaRaiseAutomationEvent UiaRaiseAutomationPropertyChangedEvent UiaRaiseStructureChangedEvent
}
