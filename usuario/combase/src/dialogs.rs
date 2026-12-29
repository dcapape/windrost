//! `oledlg`: the windows for inserting objects of other programs in a document. No program has any
//! to offer here, so there is nothing to show.

/// `OLEUI_ERR_DIALOGFAILURE`: the window could not be opened.
const FAILURE: u32 = 112;

macro_rules! no_window {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u32 {
            FAILURE
        }
    )* };
}

no_window! {
    OleUIBusyW OleUIInsertObjectA OleUIInsertObjectW OleUIPasteSpecialA OleUIPasteSpecialW
    OleUIEditLinksA OleUIEditLinksW OleUIChangeIconA OleUIChangeIconW OleUIConvertA OleUIConvertW
    OleUIObjectPropertiesA OleUIObjectPropertiesW OleUIChangeSourceA OleUIChangeSourceW
}

extern "system" fn busy() -> u32 {
    FAILURE
}

// The only one that programs ask for by number.
comun::numbered! {
    OleUIBusyA: busy = 8;
}
comun::numbers_above!(1000);
