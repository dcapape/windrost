//! `uiautomationcore`: telling a screen reader what is in the window. windrost does not have one, so
//! nobody is listening.

const S_OK: i32 = 0;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;

/// The number of a property by its GUID. Zero: it is not known.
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

/// Nobody is listening: programs ask this to avoid preparing notifications in vain.
#[unsafe(no_mangle)]
pub extern "system" fn UiaClientsAreListening() -> i32 {
    0
}

/// The proxy for the objects of the older accessibility, which does not exist either.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UiaProviderFromIAccessible(
    _object: u64,
    _child: i32,
    _flags: u32,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { *target = 0 };
    E_NOTIMPL
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UiaIAccessibleFromProvider(
    _provider: u64,
    _flags: u32,
    target: *mut u64,
    _child: u64,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { *target = 0 };
    E_NOTIMPL
}

/// Notifications that nobody collects, and forgetting whoever gave them.
macro_rules! unheard {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            S_OK
        }
    )* };
}

unheard! { UiaRaiseAutomationEvent UiaRaiseAutomationPropertyChangedEvent
UiaRaiseStructureChangedEvent UiaRaiseNotificationEvent UiaRaiseChangesEvent
UiaRaiseTextEditTextChangedEvent UiaDisconnectProvider UiaDisconnectAllProviders }
