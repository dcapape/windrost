//! A program that adds a page to the properties, for `property_pages.rs`. The page says how many files
//! it has been given and which is the first one.

#![allow(non_snake_case)]

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, E_INVALIDARG, HWND, LPARAM, S_FALSE,
    S_OK, WPARAM,
};
use windows::Win32::System::Com::{
    DVASPECT_CONTENT, FORMATETC, IClassFactory, IClassFactory_Impl, IDataObject, TYMED_HGLOBAL,
};
use windows::Win32::System::Ole::{CF_HDROP, ReleaseStgMedium};
use windows::Win32::System::Registry::HKEY;
use windows::Win32::UI::Controls::{
    CreatePropertySheetPageW, LPFNSVADDPROPSHEETPAGE, PROPSHEETPAGEW, PSP_DLGINDIRECT, PSP_USETITLE,
};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    DragQueryFileW, HDROP, IShellExtInit, IShellExtInit_Impl, IShellPropSheetExt,
    IShellPropSheetExt_Impl,
};
use windows::core::{BOOL, GUID, HRESULT, IUnknown, Interface, Ref, Result, implement, w};

const CLASS: GUID = GUID::from_u128(0x6d1f6e0a_52c4_4a37_9d0e_0c1d7a1b2c3d);

static ALIVE: AtomicU32 = AtomicU32::new(0);

#[implement(IShellExtInit, IShellPropSheetExt)]
struct Handler {
    text: RefCell<String>,
}

impl Handler {
    fn new() -> Self {
        ALIVE.fetch_add(1, Relaxed);
        Self {
            text: RefCell::default(),
        }
    }
}

impl Drop for Handler {
    fn drop(&mut self) {
        ALIVE.fetch_sub(1, Relaxed);
    }
}

impl IShellExtInit_Impl for Handler_Impl {
    fn Initialize(&self, _: *const ITEMIDLIST, data: Ref<IDataObject>, key: HKEY) -> Result<()> {
        if key.is_invalid() {
            return Err(E_INVALIDARG.into());
        }
        let Some(data) = data.as_ref() else {
            *self.text.borrow_mut() = "nothing".into();
            return Ok(());
        };
        let format = FORMATETC {
            cfFormat: CF_HDROP.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        // SAFETY: what is received is released once.
        unsafe {
            let mut medium = data.GetData(&format)?;
            let files = HDROP(medium.u.hGlobal.0);
            let count = DragQueryFileW(files, u32::MAX, None);
            let mut path = [0; 260];
            let length = DragQueryFileW(files, 0, Some(&mut path));
            let path = String::from_utf16_lossy(&path[..length as usize]);
            *self.text.borrow_mut() = format!("{count}: {path}");
            ReleaseStgMedium(&mut medium);
        }
        Ok(())
    }
}

/// `DLGTEMPLATE` with only a text, the control 501.
fn template(text: &str) -> Vec<u32> {
    let mut data: Vec<u16> = vec![0, 0x5000, 0, 0, 1, 0, 0, 227, 200, 0, 0, 0];
    data.extend([0, 0x5000, 0, 0, 8, 8, 211, 20, 501, 0xFFFF, 0x82]);
    // The control starts in a multiple of four, and there are twelve before it.
    data.extend(text.encode_utf16().chain([0, 0]));
    data.resize(data.len().next_multiple_of(2), 0);
    let pairs = data.chunks(2);
    pairs
        .map(|pair| u32::from(pair[0]) | u32::from(pair[1]) << 16)
        .collect()
}

unsafe extern "system" fn procedure(_: HWND, message: u32, _: WPARAM, _: LPARAM) -> isize {
    const INITIALIZE: u32 = 0x110;
    (message == INITIALIZE) as isize
}

impl IShellPropSheetExt_Impl for Handler_Impl {
    fn AddPages(&self, add: LPFNSVADDPROPSHEETPAGE, parameter: LPARAM) -> Result<()> {
        // It is for a test: nobody releases it.
        let template = template(&self.text.borrow()).leak();
        let mut page = PROPSHEETPAGEW {
            dwSize: size_of::<PROPSHEETPAGEW>() as u32,
            dwFlags: PSP_DLGINDIRECT | PSP_USETITLE,
            pszTitle: w!("Otro programa"),
            pfnDlgProc: Some(procedure),
            ..Default::default()
        };
        page.Anonymous1.pResource = template.as_ptr() as *mut _;
        // SAFETY: the page is whole, and is no longer used if it is not kept.
        unsafe {
            let page = CreatePropertySheetPageW(&mut page);
            match add {
                Some(add) if !page.is_invalid() && add(page, parameter).as_bool() => Ok(()),
                _ => Err(E_FAIL.into()),
            }
        }
    }

    fn ReplacePage(&self, id: u32, add: LPFNSVADDPROPSHEETPAGE, l: LPARAM) -> Result<()> {
        match id {
            7 => self.AddPages(add, l),
            _ => Err(E_FAIL.into()),
        }
    }
}

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        id: *const GUID,
        target: *mut *mut c_void,
    ) -> Result<()> {
        if outer.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let object: IUnknown = Handler::new().into();
        // SAFETY: whoever calls gives valid pointers.
        unsafe { object.query(id, target).ok() }
    }

    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}

/// # Safety
/// As in any class: the pointers are valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    class: *const GUID,
    id: *const GUID,
    target: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: whoever calls guarantees it.
    unsafe {
        if *class != CLASS {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        let factory: IUnknown = Factory.into();
        factory.query(id, target)
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if ALIVE.load(Relaxed) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}

/// For the test: how many are left.
#[unsafe(no_mangle)]
pub extern "system" fn HandlersAlive() -> u32 {
    ALIVE.load(Relaxed)
}
