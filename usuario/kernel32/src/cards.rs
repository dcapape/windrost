//! `winscard`: smart cards, such as identity documents with a chip. windrost has no driver for the
//! readers: it answers like a Windows without the service that takes care of them.

const NO_SERVICE: i32 = 0x8010_001D_u32 as i32;
const INVALID_HANDLE: i32 = 0x8010_0003_u32 as i32;

/// `SCARD_IO_REQUEST`: the protocol and the size of this record. Programs give the address of
/// these to say how they want to talk to the card.
#[unsafe(no_mangle)]
pub static g_rgSCardT0Pci: [u32; 2] = [1, 8];
#[unsafe(no_mangle)]
pub static g_rgSCardT1Pci: [u32; 2] = [2, 8];
#[unsafe(no_mangle)]
pub static g_rgSCardRawPci: [u32; 2] = [0x1_0000, 8];

macro_rules! answers {
    ($($answer:expr => { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            $answer
        }
    )*)* };
}

answers! {
    NO_SERVICE => {
        SCardListReadersA SCardListReadersW SCardListReaderGroupsA SCardListReaderGroupsW
        SCardListCardsA SCardListCardsW SCardGetStatusChangeA SCardGetStatusChangeW
        SCardLocateCardsA SCardLocateCardsW SCardGetCardTypeProviderNameA
        SCardGetCardTypeProviderNameW SCardIntroduceReaderA SCardIntroduceReaderW
        SCardForgetReaderA SCardForgetReaderW SCardConnectA SCardConnectW
        SCardGetReaderDeviceInstanceIdW SCardGetDeviceTypeIdW
    }
    // Nobody has been given one.
    INVALID_HANDLE => {
        SCardReleaseContext SCardIsValidContext SCardCancel SCardFreeMemory SCardReconnect
        SCardDisconnect SCardBeginTransaction SCardEndTransaction SCardStatusA SCardStatusW
        SCardState SCardTransmit SCardControl SCardGetAttrib SCardSetAttrib SCardGetTransmitCount
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SCardEstablishContext(
    _scope: u32,
    _: u64,
    _: u64,
    context: *mut u64,
) -> i32 {
    if !context.is_null() {
        // SAFETY: the caller guarantees it.
        unsafe { *context = 0 };
    }
    NO_SERVICE
}

/// The event that tells that the service has started.
#[unsafe(no_mangle)]
pub extern "system" fn SCardAccessStartedEvent() -> u64 {
    crate::fail(NO_SERVICE as u32);
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn SCardReleaseStartedEvent() {}
