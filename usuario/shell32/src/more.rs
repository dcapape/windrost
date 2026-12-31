//! Assorted `shell32` functions: items made from other things, the menu of some files, opening a
//! folder in its window, dragged images and names.

use crate::execute::launch;
use crate::folder;
use crate::item::{SHGetIDListFromObject, from_list, hand_over};
use crate::items::{Place, content, elements, from_path, give, resolve};
use crate::lazy::lazy;
use crate::object::{interface, method};
use crate::operation::*;
use crate::owned::{Owned, id_bytes};
use crate::sheet::{asks, properties_of, warns};
use crate::text::*;
use crate::words::from_narrow;
use crate::{E_FAIL, E_INVALIDARG, E_NOTIMPL, E_OUTOFMEMORY, FILE_NOT_FOUND, S_FALSE, S_OK};
use crate::{FOLDERS, data, info, paths, view};
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr;

const NOT_SUPPORTED: i32 = 0x8007_0032_u32 as i32;

comun::numbered! {
    ILAppendID: ILAppendID = 154;
    ILLoadFromStreamEx: ILLoadFromStreamEx = 846;
    ILSaveToStream: ILSaveToStream = 27;
    SHCloneSpecialIDList: SHCloneSpecialIDList = 89;
    SHILCreateFromPath: SHILCreateFromPath = 28;
    SHMapPIDLToSystemImageListIndex: SHMapPIDLToSystemImageListIndex = 77;
    SHGetAttributesFromDataObject: SHGetAttributesFromDataObject = 750;
    SHGetRealIDL: SHGetRealIDL = 98;
    SHLimitInputEdit: SHLimitInputEdit = 747;
    SHTestTokenMembership: SHTestTokenMembership = 245;
    SHValidateUNC: SHValidateUNC = 173;
    SHHandleUpdateImage: SHHandleUpdateImage = 193;
    CDefFolderMenu_Create2: CDefFolderMenu_Create2 = 701;
    CIDLData_CreateFromIDArray: CIDLData_CreateFromIDArray = 83;
    DAD_AutoScroll: DAD_AutoScroll = 129;
    DAD_DragEnterEx: DAD_DragEnterEx = 131;
    DAD_DragEnterEx2: DAD_DragEnterEx2 = 22;
    DAD_DragLeave: DAD_DragLeave = 132;
    DAD_DragMove: DAD_DragMove = 134;
    DAD_SetDragImage: DAD_SetDragImage = 136;
    DAD_ShowDragImage: DAD_ShowDragImage = 137;
    DriveType: DriveType = 64;
    RealDriveType: RealDriveType = 524;
    IsNetDrive: IsNetDrive = 66;
    PathIsExe: PathIsExe = 43;
    PathGetShortPath: PathGetShortPath = 92;
    PathYetAnotherMakeUniqueName: PathYetAnotherMakeUniqueName = 75;
    Win32DeleteFile: Win32DeleteFile = 164;
    GetFileNameFromBrowse: GetFileNameFromBrowse = 63;
    ReadCabinetState: ReadCabinetState = 654;
    WriteCabinetState: WriteCabinetState = 652;
    SHAlloc: SHAlloc = 196;
    SHMultiFileProperties: SHMultiFileProperties = 716;
    SHOpenPropSheetW: SHOpenPropSheetW = 80;
    SHFind_InitMenuPopup: SHFind_InitMenuPopup = 149;
    SHFindFiles: SHFindFiles = 90;
    SHAddFromPropSheetExtArray: SHAddFromPropSheetExtArray = 167;
    SHReplaceFromPropSheetExtArray: SHReplaceFromPropSheetExtArray = 170;
    Shell_MergeMenus: Shell_MergeMenus = 67;
}

#[link(name = "combase")]
unsafe extern "system" {
    fn CoTaskMemAlloc(size: usize) -> *mut u8;
}

// --- Elementos ---

/// The list of a folder, given by its list or by its object.
unsafe fn start_of(list: *const u8, folder: u64) -> Result<Vec<u8>, i32> {
    unsafe {
        if !list.is_null() {
            return Ok(content(list).to_vec());
        }
        if folder == 0 {
            return Ok(Vec::new());
        }
        let mut own = ptr::null_mut();
        match SHGetIDListFromObject(folder, &mut own) {
            S_OK => {
                let start = content(own).to_vec();
                free(own);
                Ok(start)
            }
            status => Err(status),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateItemWithParent(
    parent: *const u8,
    folder: u64,
    child: *const u8,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    if child.is_null() || id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        match start_of(parent, folder) {
            Ok(start) => hand_over(from_list(&[&start, content(child)].concat()), id, target),
            Err(status) => status,
        }
    }
}

/// Something in a folder, by its name.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateItemFromRelativeName(
    parent: u64,
    name: *const u16,
    _context: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    if parent == 0 || name.is_null() || id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let path = match crate::item::path_of(parent) {
            Ok(folder) => within(&folder, units(name)),
            Err(status) => return status,
        };
        match from_path(&path) {
            Ok(list) => hand_over(from_list(&list), id, target),
            Err(status) => status,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateShellItemArray(
    parent: *const u8,
    folder: u64,
    count: u32,
    children: *const *const u8,
    target: *mut u64,
) -> i32 {
    if children.is_null() || count == 0 || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let start = match start_of(parent, folder) {
            Ok(start) => start,
            Err(status) => return status,
        };
        let children = core::slice::from_raw_parts(children, count as usize);
        let lists = children
            .iter()
            .map(|&child| [&start[..], content(child), &[0, 0]].concat());
        let lists: Vec<_> = lists.collect();
        let lists: Vec<_> = lists.iter().map(|list| list.as_ptr()).collect();
        crate::item::SHCreateShellItemArrayFromIDLists(count, lists.as_ptr(), target)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetItemFromObject(
    thing: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    if thing == 0 || id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let mut list = ptr::null_mut();
        let status = SHGetIDListFromObject(thing, &mut list);
        if status != S_OK {
            return status;
        }
        let item = from_list(content(list));
        free(list);
        hand_over(item, id, target)
    }
}

/// The first thing some data contains. If requested, only if it contains nothing else.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetItemFromDataObject(
    data: u64,
    how: u32,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    const ONLY_IF_ONE: u32 = 0x10;
    if data == 0 || id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let files = data::files_in(data);
        match &files[..] {
            [] => E_FAIL,
            [_, _, ..] if how & ONLY_IF_ONE != 0 => E_FAIL,
            [first, ..] => match from_path(first) {
                Ok(list) => hand_over(from_list(&list), id, target),
                Err(status) => status,
            },
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHBindToFolderIDListParent(
    folder: u64,
    list: *const u8,
    id: *const u8,
    target: *mut u64,
    last: *mut *const u8,
) -> i32 {
    unsafe { SHBindToFolderIDListParentEx(folder, list, 0, id, target, last) }
}

/// The folder something is in, relative to another one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHBindToFolderIDListParentEx(
    folder: u64,
    list: *const u8,
    _context: u64,
    id: *const u8,
    target: *mut u64,
    last: *mut *const u8,
) -> i32 {
    if list.is_null() || id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let start = match start_of(ptr::null(), folder) {
            Ok(start) => start,
            Err(status) => return status,
        };
        let whole = content(list);
        let Some(child) = elements(whole).last() else {
            return E_INVALIDARG;
        };
        let end = whole.len() - child.len();
        if !last.is_null() {
            *last = list.add(end);
        }
        let own = folder::of_list(&[&start, &whole[..end]].concat());
        hand_over(own, id, target)
    }
}

/// The icon number of something in a folder, and the one for when it is selected.
unsafe extern "system" fn SHMapPIDLToSystemImageListIndex(
    folder: u64,
    child: *const u8,
    selected: *mut i32,
) -> i32 {
    unsafe {
        let Ok(start) = start_of(ptr::null(), folder) else {
            return -1;
        };
        let list = [&start[..], content(child), &[0, 0]].concat();
        let index = resolve(list.as_ptr()).map_or(-1, |place| info::image_of(&place));
        if !selected.is_null() {
            *selected = index;
        }
        index
    }
}

unsafe extern "system" fn SHCloneSpecialIDList(owner: u64, which: i32, create: i32) -> *mut u8 {
    const CREATE: i32 = 0x8000;
    let which = which | if create != 0 { CREATE } else { 0 };
    let mut list = ptr::null_mut();
    unsafe { crate::items::SHGetSpecialFolderLocation(owner, which, &mut list) };
    list
}

unsafe extern "system" fn SHILCreateFromPath(
    path: *const u16,
    target: *mut *mut u8,
    attributes: *mut u32,
) -> i32 {
    unsafe {
        let wanted = attributes.as_ref().copied().unwrap_or(0);
        crate::items::SHParseDisplayName(path, 0, target, wanted, attributes)
    }
}

/// Joins an item to a list, which it consumes, and returns the new one.
unsafe extern "system" fn ILAppendID(list: *mut u8, one: *const u8, at_end: i32) -> *mut u8 {
    if one.is_null() {
        return list;
    }
    unsafe {
        let size = one.cast::<u16>().read_unaligned() as usize;
        let one = core::slice::from_raw_parts(one, size);
        let old = content(list);
        let whole = match at_end {
            0 => [one, old].concat(),
            _ => [old, one].concat(),
        };
        let mut made = ptr::null_mut();
        give(&mut made, &whole);
        free(list);
        made
    }
}

type Transfer = unsafe extern "system" fn(u64, *mut u8, u32, *mut u32) -> i32;

/// The size and the list.
unsafe extern "system" fn ILSaveToStream(stream: u64, list: *const u8) -> i32 {
    if stream == 0 {
        return E_INVALIDARG;
    }
    unsafe {
        let list = [content(list), &[0, 0]].concat();
        let mut data = (list.len() as u32).to_le_bytes().to_vec();
        data.extend(list);
        let (size, mut done) = (data.len() as u32, 0);
        let status = method::<Transfer>(stream, 4)(stream, data.as_mut_ptr(), size, &mut done);
        match status {
            0.. if done != size => E_FAIL,
            status => status,
        }
    }
}

unsafe extern "system" fn ILLoadFromStreamEx(stream: u64, target: *mut *mut u8) -> i32 {
    /// A list cannot be larger.
    const MOST: u32 = 1 << 20;
    if stream == 0 || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = ptr::null_mut();
        let read = |target: *mut u8, size: u32| {
            let mut done = 0;
            let status = method::<Transfer>(stream, 3)(stream, target, size, &mut done);
            status >= 0 && done == size
        };
        let mut size = 0u32;
        if !read((&raw mut size).cast(), 4) || size > MOST {
            return E_FAIL;
        }
        // The final zeros are there even if they are not in the input.
        let mut data = alloc::vec![0; size as usize + 2];
        if !read(data.as_mut_ptr(), size) || !is_whole(&data) {
            return E_FAIL;
        }
        give(target, content(data.as_ptr()))
    }
}

/// Whether each item fits in what there is.
fn is_whole(mut data: &[u8]) -> bool {
    loop {
        let Some(size) = data.first_chunk() else {
            return false;
        };
        match u16::from_le_bytes(*size) as usize {
            0 => return true,
            1 => return false,
            size => match data.get(size..) {
                Some(rest) => data = rest,
                None => return false,
            },
        }
    }
}

/// The same one: the lists here already say everything there is to say.
unsafe extern "system" fn SHGetRealIDL(_folder: u64, list: *const u8, target: *mut *mut u8) -> i32 {
    if list.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { give(target, content(list)) }
}

/// The attributes that all the files in some data have, and how many files there are.
unsafe extern "system" fn SHGetAttributesFromDataObject(
    data: u64,
    mask: u32,
    attributes: *mut u32,
    count: *mut u32,
) -> i32 {
    if data == 0 {
        return E_INVALIDARG;
    }
    let files = unsafe { data::files_in(data) };
    let each = files
        .iter()
        .map(|path| info::shell_attributes(&Place::Path(path.clone())));
    let common = each.fold(mask, |all, one| all & one);
    let common = if files.is_empty() { 0 } else { common };
    unsafe {
        if !attributes.is_null() {
            *attributes = common;
        }
        if !count.is_null() {
            *count = files.len() as u32;
        }
    }
    S_OK
}

/// `DEFCONTEXTMENU`.
#[repr(C)]
pub struct MenuAsked {
    owner: u64,
    callback: u64,
    folder_list: *const u8,
    folder: u64,
    count: u32,
    children: *const *const u8,
}

/// The menu of some files: the one their folder gives. The program is not asked, through its
/// function, what it wants to add.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateDefaultContextMenu(
    asked: *const MenuAsked,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    type Things =
        unsafe extern "system" fn(u64, u64, u32, *const *const u8, *const u8, u64, *mut u64) -> i32;
    type Whole = unsafe extern "system" fn(u64, u64, *const u8, *mut u64) -> i32;
    if asked.is_null() || id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let asked = &*asked;
        *target = 0;
        let folder = match asked.folder {
            0 => Owned(folder::of_list(content(asked.folder_list))),
            folder => Owned::new(folder),
        };
        let owner = asked.owner;
        match asked.count {
            0 => method::<Whole>(folder.0, 8)(folder.0, owner, id, target),
            count => method::<Things>(folder.0, 10)(
                folder.0,
                owner,
                count,
                asked.children,
                id,
                0,
                target,
            ),
        }
    }
}

const CONTEXT_MENU: u128 = interface(0x214E4);

unsafe extern "system" fn CDefFolderMenu_Create2(
    folder_list: *const u8,
    owner: u64,
    count: u32,
    children: *const *const u8,
    folder: u64,
    callback: u64,
    _key_count: u32,
    _keys: u64,
    target: *mut u64,
) -> i32 {
    let asked = MenuAsked {
        owner,
        callback,
        folder_list,
        folder,
        count,
        children,
    };
    unsafe { SHCreateDefaultContextMenu(&asked, id_bytes(CONTEXT_MENU).as_ptr(), target) }
}

unsafe extern "system" fn CIDLData_CreateFromIDArray(
    folder: *const u8,
    count: u32,
    children: *const *const u8,
    target: *mut u64,
) -> i32 {
    let id = id_bytes(data::DATA_OBJECT);
    unsafe { folder::SHCreateDataObject(folder, count, children, 0, id.as_ptr(), target) }
}

/// `CSFV`, the old way of requesting a view.
#[repr(C)]
pub struct OldView {
    size: u32,
    owner: u64,
    folder: u64,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateShellFolderViewEx(
    asked: *const OldView,
    target: *mut u64,
) -> i32 {
    if asked.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = match (*asked).folder {
            0 => return E_INVALIDARG,
            folder => view::new(folder, 0),
        };
    }
    S_OK
}

// --- Opening a folder ---

const EXPLORER: &str = r"C:\Windows\explorer.exe";

/// Opens a folder in its window. Returns the process, which must be closed.
pub fn open_folder(path: &[u16], show: i32) -> Result<u64, u32> {
    let line = [&wide("explorer.exe \"")[..], path, &wide("\"")].concat();
    launch(&wide(EXPLORER), &line, &[], show, false)
}

/// Opens a folder with some things selected. Without any, what is given is what gets selected in
/// its own folder.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHOpenFolderAndSelectItems(
    folder: *const u8,
    count: u32,
    children: *const *const u8,
    _flags: u32,
) -> i32 {
    /// A command line cannot be longer.
    const LONGEST: usize = 32000;
    const NORMAL: i32 = 1;
    if folder.is_null() || children.is_null() && count > 0 {
        return E_INVALIDARG;
    }
    unsafe {
        let own = content(folder);
        let children = match count {
            0 => Vec::new(),
            _ => core::slice::from_raw_parts(children, count as usize).to_vec(),
        };
        // They may be absolute or relative to the folder.
        let lists = children.iter().map(|&child| match content(child) {
            whole if whole.starts_with(own) && !own.is_empty() => whole.to_vec(),
            child => [own, child].concat(),
        });
        let mut lists: Vec<_> = lists.collect();
        if lists.is_empty() {
            lists.push(own.to_vec());
        }
        let mut line = wide("explorer.exe /select");
        for list in lists {
            let Some(Place::Path(path)) = resolve([&list[..], &[0, 0]].concat().as_ptr()) else {
                return E_INVALIDARG;
            };
            if info::attributes(&path) == u32::MAX {
                return FILE_NOT_FOUND;
            }
            if line.len() + path.len() < LONGEST {
                line.extend([&wide(",\"")[..], &path, &wide("\"")].concat());
            }
        }
        match launch(&wide(EXPLORER), &line, &[], NORMAL, false) {
            Ok(process) => {
                crate::execute::close(process);
                S_OK
            }
            Err(error) => (0x8007_0000 | error) as i32,
        }
    }
}

// --- Propiedades ---

unsafe extern "system" fn SHMultiFileProperties(data: u64, _flags: u32) -> i32 {
    if data == 0 {
        return E_INVALIDARG;
    }
    let files = unsafe { data::files_in(data) };
    match !files.is_empty() && properties_of(0, &files) {
        true => S_OK,
        false => E_FAIL,
    }
}

// Those exported only by name share a number with others from `shlwapi`, which here is the same
// DLL.

/// The pages are provided by extensions, and none is loaded: there is nothing to open.
extern "system" fn SHOpenPropSheetW(
    _title: u64,
    _keys: u64,
    _count: u32,
    _class: u64,
    _data: u64,
    _browser: u64,
    _page: u64,
) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn SHCreatePropSheetExtArray(_key: u64, _name: u64, _most: u32) -> u64 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn SHDestroyPropSheetExtArray(_all: u64) {}

extern "system" fn SHAddFromPropSheetExtArray(_all: u64, _add: u64, _parameter: u64) -> u32 {
    0
}

extern "system" fn SHReplaceFromPropSheetExtArray(
    _all: u64,
    _page: u32,
    _replace: u64,
    _parameter: u64,
) -> u32 {
    0
}

// --- Folders and names ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetFolderPathEx(
    id: *const u8,
    _flags: u32,
    _token: u64,
    target: *mut u16,
    size: u32,
) -> i32 {
    const TOO_SHORT: i32 = 0x8007_007A_u32 as i32;
    if id.is_null() || target.is_null() || size == 0 {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let id = crate::object::guid(id);
        let Some(folder) = FOLDERS.iter().find(|folder| folder.id == id) else {
            return FILE_NOT_FOUND;
        };
        let path = crate::place(folder, true);
        if path.len() > size as usize {
            return TOO_SHORT;
        }
        target.copy_from_nonoverlapping(path.as_ptr(), path.len());
    }
    S_OK
}

/// Translated names are stored in `desktop.ini`, which is not looked at here.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetLocalizedName(
    path: *const u16,
    target: *mut u16,
    size: u32,
    _id: *mut i32,
) -> i32 {
    if path.is_null() || target.is_null() || size == 0 {
        return E_INVALIDARG;
    }
    unsafe { *target = 0 };
    FILE_NOT_FOUND
}

#[unsafe(no_mangle)]
pub extern "system" fn SHRemoveLocalizedName(_path: u64) -> i32 {
    NOT_SUPPORTED
}

/// Makes sure that a place can be written to: that there is a disk and a folder.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHPathPrepareForWriteW(
    owner: u64,
    _enable: u64,
    path: *const u16,
    flags: u32,
) -> i32 {
    const CREATE: u32 = 1;
    const ASK_TO_CREATE: u32 = 2;
    const IGNORE_NAME: u32 = 4;
    const PATH_NOT_FOUND: i32 = 0x8007_0003_u32 as i32;
    let path = match full(unsafe { units(path) }) {
        Ok(path) => path,
        Err(error) => return (0x8007_0000 | error) as i32,
    };
    let folder = match flags & IGNORE_NAME {
        0 => &path[..],
        _ => split(&path).0,
    };
    if paths::is_folder(folder) {
        return S_OK;
    }
    if owner != 0 && flags & ASK_TO_CREATE != 0 {
        let text = [
            &wide("La carpeta «")[..],
            folder,
            &wide("» no existe. ¿Quieres crearla?"),
        ];
        if !asks(owner, "Crear carpeta", &text.concat()) {
            return (0x8007_0000 | CANCELLED) as i32;
        }
    } else if flags & (CREATE | ASK_TO_CREATE) == 0 {
        return PATH_NOT_FOUND;
    }
    match create_folders(folder) {
        Ok(()) => S_OK,
        Err(error) => (0x8007_0000 | error) as i32,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHPathPrepareForWriteA(
    owner: u64,
    enable: u64,
    path: *const u8,
    flags: u32,
) -> i32 {
    let path = terminated(&unsafe { from_narrow(path) });
    unsafe { SHPathPrepareForWriteW(owner, enable, path.as_ptr(), flags) }
}

comun::numbered! {
    SHGetNewLinkInfoA: SHGetNewLinkInfoA = 179;
    SHGetNewLinkInfoW: SHGetNewLinkInfoW = 180;
}

/// What a shortcut to something would be called, in a folder where it must not overwrite anything.
unsafe extern "system" fn SHGetNewLinkInfoW(
    to: *const u16,
    folder: *const u16,
    target: *mut u16,
    must_copy: *mut i32,
    flags: u32,
) -> i32 {
    const BY_LIST: u32 = 1;
    const NO_UNIQUE: u32 = 4;
    const NO_EXTENSION: u32 = 0x10;
    if to.is_null() || target.is_null() {
        return 0;
    }
    unsafe {
        let path = match flags & BY_LIST {
            0 => units(to).to_vec(),
            _ => match resolve(to.cast()) {
                Some(Place::Path(path)) => path,
                _ => return 0,
            },
        };
        let shown = info::shown_name(&path);
        let shown = match paths::is_folder(&path) {
            true => &shown[..],
            false => &shown[..paths::extension_start(&shown)],
        };
        // What cannot go in a name, such as the colon of a drive.
        let is_good = |&c: &u16| !"\\/:*?\"<>|".encode_utf16().any(|bad| bad == c);
        let shown: Vec<u16> = shown.iter().copied().filter(is_good).collect();
        let name = [&shown[..], &wide(" - Acceso directo.lnk")].concat();
        let mut whole = within(units(folder), &name);
        if flags & NO_UNIQUE == 0 && attributes(&whole).is_some() {
            whole = numbered_name(&whole);
        }
        if flags & NO_EXTENSION != 0 {
            whole.truncate(whole.len() - 4);
        }
        if whole.len() >= MAX_PATH {
            return 0;
        }
        put(target, &whole);
        if !must_copy.is_null() {
            let extension = &path[paths::extension_start(&path)..];
            *must_copy = same(extension, &wide(".lnk")) as i32;
        }
    }
    1
}

unsafe extern "system" fn SHGetNewLinkInfoA(
    to: *const u8,
    folder: *const u8,
    target: *mut u8,
    must_copy: *mut i32,
    flags: u32,
) -> i32 {
    const BY_LIST: u32 = 1;
    let mut name = [0; MAX_PATH];
    unsafe {
        let own = match flags & BY_LIST {
            0 => Some(terminated(&from_narrow(to))),
            _ => None,
        };
        let to = own.as_ref().map_or(to.cast(), |own| own.as_ptr());
        let folder = terminated(&from_narrow(folder));
        let done = SHGetNewLinkInfoW(to, folder.as_ptr(), name.as_mut_ptr(), must_copy, flags);
        if done != 0 {
            let name = String::from_utf16_lossy(units(name.as_ptr()));
            target.copy_from_nonoverlapping(name.as_ptr(), name.len());
            *target.add(name.len()) = 0;
        }
        done
    }
}

unsafe extern "system" fn PathYetAnotherMakeUniqueName(
    target: *mut u16,
    folder: *const u16,
    _short: *const u16,
    name: *const u16,
) -> i32 {
    unsafe {
        let mut path = within(units(folder), units(name));
        if attributes(&path).is_some() {
            path = numbered_name(&path);
        }
        if target.is_null() || path.len() >= MAX_PATH {
            return 0;
        }
        put(target, &path);
    }
    1
}

unsafe extern "system" fn PathIsExe(path: *const u16) -> i32 {
    let path = unsafe { units(path) };
    let extension = &path[paths::extension_start(path)..];
    let programs = [".exe", ".com", ".bat", ".cmd", ".pif", ".scr", ".lnk"];
    programs.iter().any(|kind| same(extension, &wide(kind))) as i32
}

/// Short names are not stored: the short path is the same one.
unsafe extern "system" fn PathGetShortPath(_path: *mut u16) {}

unsafe extern "system" fn Win32DeleteFile(path: *const u16) -> i32 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn DeleteFileW(path: *const u16) -> i32;
    }
    unsafe { DeleteFileW(path) }
}

unsafe extern "system" fn DriveType(drive: i32) -> i32 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
    }
    let Ok(at @ 0..26) = u16::try_from(drive) else {
        return 0;
    };
    let root = [b'A' as u16 + at, COLON, BACKSLASH, 0];
    // SAFETY: it ends in a null.
    unsafe { GetDriveTypeW(root.as_ptr()) as i32 }
}

extern "system" fn RealDriveType(drive: i32, _may_ask_the_net: i32) -> i32 {
    // SAFETY: it has no requirements.
    unsafe { DriveType(drive) }
}

extern "system" fn IsNetDrive(drive: i32) -> i32 {
    const REMOTE: i32 = 4;
    // SAFETY: it has no requirements.
    (unsafe { DriveType(drive) } == REMOTE) as i32
}

/// Expands the variables of a text in place. If it does not fit, the text is left as it was.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DoEnvironmentSubstW(text: *mut u16, size: u32) -> u32 {
    if text.is_null() {
        return 0;
    }
    unsafe {
        let whole = crate::execute::expanded(units(text));
        if whole.len() >= size as usize {
            return size & 0xFFFF;
        }
        put(text, &whole);
        (whole.len() as u32 + 1) & 0xFFFF | 1 << 16
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DoEnvironmentSubstA(text: *mut u8, size: u32) -> u32 {
    if text.is_null() {
        return 0;
    }
    unsafe {
        let whole = crate::execute::expanded(&from_narrow(text));
        let whole = String::from_utf16_lossy(&whole);
        if whole.len() >= size as usize {
            return size & 0xFFFF;
        }
        text.copy_from_nonoverlapping(whole.as_ptr(), whole.len());
        *text.add(whole.len()) = 0;
        (whole.len() as u32 + 1) & 0xFFFF | 1 << 16
    }
}

/// Splits the command of a protocol: the program, its full line and only what follows it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHEvaluateSystemCommandTemplate(
    template: *const u16,
    program: *mut *mut u16,
    line: *mut *mut u16,
    parameters: *mut *mut u16,
) -> i32 {
    const QUOTE: u16 = b'"' as u16;
    if template.is_null() || program.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *program = ptr::null_mut();
        let whole = crate::execute::expanded(units(template));
        let (name, rest) = match &whole[..] {
            [QUOTE, inside @ ..] => {
                let end = inside.iter().position(|&c| c == QUOTE);
                let end = end.unwrap_or(inside.len());
                (&inside[..end], inside.get(end + 1..).unwrap_or(&[]))
            }
            whole => whole.split_at(
                whole
                    .iter()
                    .position(|&c| c == b' ' as u16)
                    .unwrap_or(whole.len()),
            ),
        };
        let Some(path) = crate::execute::search(None, name) else {
            return FILE_NOT_FOUND;
        };
        let start = rest.iter().position(|&c| c != b' ' as u16);
        let rest = &rest[start.unwrap_or(rest.len())..];
        let mut own_line = [&[QUOTE], &path[..], &[QUOTE]].concat();
        if !rest.is_empty() {
            own_line.push(b' ' as u16);
            own_line.extend(rest);
        }
        let texts = [
            (program, &path[..]),
            (line, &own_line[..]),
            (parameters, rest),
        ];
        for (target, text) in texts {
            if target.is_null() {
                continue;
            }
            *target = allocated(text);
            if (*target).is_null() {
                return E_OUTOFMEMORY;
            }
        }
    }
    S_OK
}

// --- Programas ---

/// `SHCREATEPROCESSINFOW`.
#[repr(C)]
pub struct ProcessAsked {
    size: u32,
    mask: u32,
    owner: u64,
    file: *const u16,
    parameters: *const u16,
    folder: *const u16,
    user: u64,
    process_security: u64,
    thread_security: u64,
    inherits: i32,
    flags: u32,
    startup: u64,
    created: u64,
}

/// There is only one user here: it is opened like any other program.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateProcessAsUserW(asked: *const ProcessAsked) -> i32 {
    let Some(asked) = (unsafe { asked.as_ref() }) else {
        return 0;
    };
    unsafe {
        let mut line = [&wide("\"")[..], units(asked.file), &wide("\" ")].concat();
        line.extend(units(asked.parameters));
        line.push(0);
        crate::execute::CreateProcessW(
            asked.file,
            line.as_mut_ptr(),
            asked.process_security,
            asked.thread_security,
            asked.inherits,
            asked.flags,
            0,
            asked.folder,
            asked.startup as *const _,
            asked.created as *mut _,
        )
    }
}

/// `OPENFILENAMEW`.
#[repr(C)]
pub struct FileAsked {
    size: u32,
    owner: u64,
    instance: u64,
    filter: *const u16,
    own_filter: u64,
    own_filter_size: u32,
    filter_index: u32,
    file: *mut u16,
    file_size: u32,
    title_file: u64,
    title_size: u32,
    folder: *const u16,
    title: *const u16,
    flags: u32,
    offsets: u32,
    extension: *const u16,
    rest: [u64; 5],
}

lazy! { c"comdlg32.dll":
    fn GetOpenFileNameW(asked: *mut FileAsked) -> i32;
}

/// The box for opening a file, for "Examinar…".
unsafe extern "system" fn GetFileNameFromBrowse(
    owner: u64,
    file: *mut u16,
    size: u32,
    folder: *const u16,
    extension: *const u16,
    filter: *const u16,
    title: *const u16,
) -> i32 {
    const NO_READ_ONLY: u32 = 4;
    const MUST_EXIST: u32 = 0x1000;
    const NEW_LOOK: u32 = 0x8_0000;
    const KEEP_FOLDER: u32 = 8;
    let mut asked = FileAsked {
        size: size_of::<FileAsked>() as u32,
        owner,
        instance: 0,
        filter,
        own_filter: 0,
        own_filter_size: 0,
        filter_index: 0,
        file,
        file_size: size,
        title_file: 0,
        title_size: 0,
        folder,
        title,
        flags: NO_READ_ONLY | MUST_EXIST | NEW_LOOK | KEEP_FOLDER,
        offsets: 0,
        extension,
        rest: [0; 5],
    };
    unsafe { GetOpenFileNameW(&mut asked) }
}

// --- Dragged images ---

lazy! { c"comctl32.dll":
    fn ImageList_BeginDrag(list: u64, at: i32, dx: i32, dy: i32) -> i32;
    fn ImageList_DragEnter(window: u64, x: i32, y: i32) -> i32;
    fn ImageList_DragLeave(window: u64) -> i32;
    fn ImageList_DragMove(x: i32, y: i32) -> i32;
    fn ImageList_DragShowNolock(show: i32) -> i32;
    fn ImageList_EndDrag();
}

/// A point that travels in a register: `x` in the low half and `y` in the high half.
fn point(both: u64) -> (i32, i32) {
    (both as i32, (both >> 32) as i32)
}

/// Without a list, dragging ends.
unsafe extern "system" fn DAD_SetDragImage(list: u64, hot_spot: *const [i32; 2]) -> i32 {
    unsafe {
        let Some(&[x, y]) = hot_spot.as_ref().filter(|_| list != 0) else {
            ImageList_EndDrag();
            return 1;
        };
        ImageList_BeginDrag(list, 0, x, y)
    }
}

extern "system" fn DAD_DragEnterEx(window: u64, at: u64) -> i32 {
    let (x, y) = point(at);
    // SAFETY: no lleva punteros.
    unsafe { ImageList_DragEnter(window, x, y) }
}

extern "system" fn DAD_DragEnterEx2(window: u64, at: u64, _data: u64) -> i32 {
    DAD_DragEnterEx(window, at)
}

extern "system" fn DAD_DragLeave() -> i32 {
    // SAFETY: no lleva punteros.
    unsafe { ImageList_DragLeave(0) }
}

extern "system" fn DAD_DragMove(at: u64) -> i32 {
    let (x, y) = point(at);
    // SAFETY: no lleva punteros.
    unsafe { ImageList_DragMove(x, y) }
}

extern "system" fn DAD_ShowDragImage(show: i32) -> i32 {
    // SAFETY: no lleva punteros.
    unsafe { ImageList_DragShowNolock(show) }
}

/// Moves the visible part of a window if something is dragged along its edge: here each window does
/// it.
extern "system" fn DAD_AutoScroll(_window: u64, _samples: u64, _at: u64) -> i32 {
    0
}

// --- Menus ---

/// `MENUITEMINFOW`.
#[repr(C)]
pub struct MenuItem {
    size: u32,
    mask: u32,
    kind: u32,
    state: u32,
    id: u32,
    menu: u64,
    checked: u64,
    unchecked: u64,
    data: u64,
    text: *mut u16,
    length: u32,
    bitmap: u64,
}

lazy! { c"user32.dll":
    fn CreatePopupMenu() -> u64;
    fn GetMenuItemCount(menu: u64) -> i32;
    fn GetMenuItemInfoW(menu: u64, at: u32, by_position: i32, item: *mut MenuItem) -> i32;
    fn InsertMenuItemW(menu: u64, at: u32, by_position: i32, item: *const MenuItem) -> i32;
    fn SendMessageW(window: u64, message: u32, wide: u64, long: u64) -> u64;
}

/// Inserts the lines of a menu into another, with shifted numbers. Returns the first one that is
/// left free.
unsafe extern "system" fn Shell_MergeMenus(
    target: u64,
    source: u64,
    at: u32,
    added: u32,
    most: u32,
    how: u32,
) -> u32 {
    const WITH_LINE: u32 = 1;
    const SUBMENUS: u32 = 4;
    const ALL: u32 = 0x1FF & !0x10;
    const LINE: u32 = 0x800;
    const KIND_ONLY: u32 = 0x100;
    let mut next = added;
    unsafe {
        let item = |text: *mut u16, length: u32| MenuItem {
            size: size_of::<MenuItem>() as u32,
            mask: ALL,
            kind: 0,
            state: 0,
            id: 0,
            menu: 0,
            checked: 0,
            unchecked: 0,
            data: 0,
            text,
            length,
            bitmap: 0,
        };
        let (mut at, before) = (at, GetMenuItemCount(target));
        at = at.min(before.max(0) as u32);
        for index in 0..GetMenuItemCount(source).max(0) as u32 {
            let mut text = [0u16; 256];
            let mut one = item(text.as_mut_ptr(), text.len() as u32);
            if GetMenuItemInfoW(source, index, 1, &mut one) == 0 {
                continue;
            }
            if one.menu != 0 {
                let copy = CreatePopupMenu();
                let last = Shell_MergeMenus(copy, one.menu, 0, added, most, how & SUBMENUS);
                next = next.max(last);
                one.menu = copy;
            } else if one.kind & LINE == 0 {
                let id = one.id + added;
                if id > most {
                    continue;
                }
                one.id = id;
                next = next.max(id + 1);
            }
            if InsertMenuItemW(target, at, 1, &one) != 0 {
                at += 1;
            }
        }
        if how & WITH_LINE != 0 && before > 0 && at > 0 {
            let mut line = item(ptr::null_mut(), 0);
            (line.mask, line.kind) = (KIND_ONLY, LINE);
            InsertMenuItemW(target, at, 1, &line);
        }
    }
    next
}

/// An edit box in which the name of something is typed.
unsafe extern "system" fn SHLimitInputEdit(edit: u64, _folder: u64) -> i32 {
    const SET_LIMIT: u32 = 0xC5;
    const LONGEST_NAME: u64 = 255;
    unsafe { SendMessageW(edit, SET_LIMIT, LONGEST_NAME, 0) };
    S_OK
}

// --- What does not exist ---

/// Whether the user belongs to a group of the computer: they are an administrator, and one of the
/// users.
extern "system" fn SHTestTokenMembership(_token: u64, group: u32) -> i32 {
    const ADMINISTRATORS: u32 = 544;
    const USERS: u32 = 545;
    matches!(group, ADMINISTRATORS | USERS) as i32
}

/// There are no network folders to connect to.
extern "system" fn SHValidateUNC(owner: u64, _path: u64, how: u32) -> i32 {
    const NO_WINDOWS: u32 = 2;
    if owner != 0 && how & NO_WINDOWS == 0 {
        warns(
            owner,
            "Ubicación de red",
            "windrost no puede abrir carpetas de otros equipos.",
        );
    }
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn SHStartNetConnectionDialogW(_owner: u64, _name: u64, _kind: u32) -> i32 {
    NOT_SUPPORTED
}

/// Icons are looked up every time: there is nothing to update.
extern "system" fn SHHandleUpdateImage(_extra: u64) -> i32 {
    -1
}

#[unsafe(no_mangle)]
pub extern "system" fn SHUpdateImageW(_name: u64, _index: i32, _flags: u32, _image: i32) {}

#[unsafe(no_mangle)]
pub extern "system" fn SHUpdateImageA(_name: u64, _index: i32, _flags: u32, _image: i32) {}

/// Notifications arrive as messages to its window, whichever thread it belongs to.
#[unsafe(no_mangle)]
pub extern "system" fn SHChangeNotifyRegisterThread(_how: u32) {}

/// No longer done since Windows Vista.
#[unsafe(no_mangle)]
pub extern "system" fn SHLoadInProc(_class: u64) -> i32 {
    E_NOTIMPL
}

#[unsafe(no_mangle)]
pub extern "system" fn SHInvokePrinterCommandW(
    _owner: u64,
    _action: u32,
    _first: u64,
    _second: u64,
    _modal: i32,
) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn SHInvokePrinterCommandA(
    owner: u64,
    action: u32,
    first: u64,
    second: u64,
    modal: i32,
) -> i32 {
    SHInvokePrinterCommandW(owner, action, first, second, modal)
}

/// The file finder.
extern "system" fn SHFind_InitMenuPopup(_menu: u64, _owner: u64, _first: u32, _last: u32) -> u64 {
    0
}

extern "system" fn SHFindFiles(_folder: u64, _saved: u64) -> i32 {
    0
}

/// Nobody counts unread mail.
#[unsafe(no_mangle)]
pub extern "system" fn SHGetUnreadMailCountW(
    _key: u64,
    _address: u64,
    _count: u64,
    _time: u64,
    _command: u64,
    _size: u32,
) -> i32 {
    FILE_NOT_FOUND
}

#[unsafe(no_mangle)]
pub extern "system" fn SHSetUnreadMailCountW(_address: u64, _count: u32, _command: u64) -> i32 {
    NOT_SUPPORTED
}

#[unsafe(no_mangle)]
pub extern "system" fn SHEnumerateUnreadMailAccountsW(
    _key: u64,
    _at: u32,
    _target: u64,
    _size: u32,
) -> i32 {
    FILE_NOT_FOUND
}

/// There are no folder libraries.
#[unsafe(no_mangle)]
pub extern "system" fn SHResolveLibrary(_item: u64) -> i32 {
    NOT_SUPPORTED
}

#[unsafe(no_mangle)]
pub extern "system" fn SHShowManageLibraryUI(
    _item: u64,
    _owner: u64,
    _title: u64,
    _text: u64,
    _options: u32,
) -> i32 {
    NOT_SUPPORTED
}

/// Nor properties that last as long as it takes to open something.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetTemporaryPropertyForItem(
    _item: u64,
    _key: u64,
    target: *mut [u64; 3],
) -> i32 {
    if !target.is_null() {
        unsafe { target.write([0; 3]) };
    }
    E_NOTIMPL
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AssocGetDetailsOfPropKey(
    folder: u64,
    child: *const u8,
    key: *const u8,
    target: *mut [u64; 3],
    found: *mut i32,
) -> i32 {
    type Detail = unsafe extern "system" fn(u64, *const u8, *const u8, *mut [u64; 3]) -> i32;
    if folder == 0 || child.is_null() || key.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let Some(own) = crate::owned::ask(folder, folder::FOLDER_2) else {
            return E_FAIL;
        };
        let status = method::<Detail>(own.0, 11)(own.0, child, key, target);
        if !found.is_null() {
            *found = (status == S_OK) as i32;
        }
        if status == S_FALSE { S_OK } else { status }
    }
}

// --- Sueltas ---

unsafe extern "system" fn SHAlloc(size: usize) -> *mut u8 {
    unsafe { CoTaskMemAlloc(size) }
}

/// `CABINETSTATE`: how Explorer opens folders. Each one in the same window.
unsafe extern "system" fn ReadCabinetState(target: *mut u16, size: i32) -> i32 {
    /// The state of each view is saved and the full path is shown in the title.
    const FLAGS: u16 = 1;
    /// The menus common to all users.
    const MENU_FOR_ALL: u32 = 0x20;
    if target.is_null() || size < 12 {
        return 0;
    }
    unsafe {
        target.write_unaligned(12);
        target.add(1).write_unaligned(2);
        target.add(2).write_unaligned(FLAGS);
        target.add(3).write_unaligned(0);
        target.add(4).cast::<u32>().write_unaligned(MENU_FOR_ALL);
    }
    1
}

extern "system" fn WriteCabinetState(_state: u64) -> i32 {
    0
}

/// The object left by the program so that extensions know it is still open.
static HOST: comun::user::Lock<u64> = comun::user::Lock::new(0);

#[unsafe(no_mangle)]
pub extern "system" fn SHSetInstanceExplorer(object: u64) {
    *HOST.lock() = object;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetInstanceExplorer(target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let object = *HOST.lock();
    unsafe {
        *target = object;
        if object == 0 {
            return E_FAIL;
        }
        crate::object::add_reference(object);
    }
    S_OK
}
