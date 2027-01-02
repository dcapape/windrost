//! Dragging between programs, with the mouse: text boxes, rich ones, files and OLE targets. It opens
//! two windows, each one in a process of its own, and the test drags from one to the other. Each
//! field selects all its text when it changes, so that the next drag can take it.

use std::cell::RefCell;
use std::process::{Command, ExitCode};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, LoadLibraryW};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Controls::EM_SETSEL;
use windows::Win32::UI::Controls::RichEdit::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, Ref, Result, implement, w};

const FILE: &str = r"C:\Users\usuario\arrastrado.txt";
const WINDOW: (i32, i32) = (370, 440);

thread_local! {
    /// The fields of this window, with their name and the last text that they had.
    static FIELDS: RefCell<Vec<(HWND, String, String)>> = const { RefCell::new(Vec::new()) };
}

fn side() -> &'static str {
    match std::env::args().nth(1) {
        Some(_) => "derecha",
        None => "izquierda",
    }
}

fn text_of(window: HWND) -> String {
    let mut text = [0; 300];
    // SAFETY: the text has room.
    let length = unsafe { GetWindowTextW(window, &mut text) };
    String::from_utf16_lossy(&text[..length as usize]).replace("\r\n", "|")
}

/// Without the end of the last paragraph, which a rich field also selects with -1 and would be dragged
/// too.
fn select_all(window: HWND) {
    // SAFETY: the messages carry no pointers.
    unsafe {
        let length = GetWindowTextLengthW(window) as isize;
        SendMessageW(window, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(length)));
    }
}

/// The format of the last letter of a rich field.
fn is_bold(window: HWND) -> bool {
    let mut format = CHARFORMATW {
        cbSize: size_of::<CHARFORMATW>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure lasts for the whole call.
    unsafe {
        let (last, end) = (WPARAM(i32::MAX as usize), LPARAM(i32::MAX as isize));
        SendMessageW(window, EM_SETSEL, Some(last), Some(end));
        let format = LPARAM(&raw mut format as isize);
        let selection = WPARAM(SCF_SELECTION as usize);
        SendMessageW(window, EM_GETCHARFORMAT, Some(selection), Some(format));
    }
    format.dwEffects.contains(CFE_BOLD)
}

/// Says which fields have changed.
fn look() {
    let fields: Vec<_> = FIELDS.with(|fields| fields.borrow().clone());
    for (at, (window, name, before)) in fields.into_iter().enumerate() {
        let now = text_of(window);
        if now == before {
            continue;
        }
        let bold = match name.as_str() {
            "enriquecido" => format!(", negrita {}", is_bold(window)),
            _ => String::new(),
        };
        FIELDS.with(|fields| fields.borrow_mut()[at].2 = now.clone());
        select_all(window);
        println!("{} {name}: «{now}»{bold}", side());
    }
}

/// A target of OLE, which only looks at what comes.
#[implement(IDropTarget)]
struct Zone;

fn format_of(format: u16) -> FORMATETC {
    FORMATETC {
        cfFormat: format,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

unsafe fn describe(data: &IDataObject) -> Result<String> {
    unsafe {
        let mut medium = data.GetData(&format_of(CF_UNICODETEXT.0))?;
        let block = medium.u.hGlobal;
        let units = GlobalSize(block) / 2;
        let units = std::slice::from_raw_parts(GlobalLock(block).cast::<u16>(), units);
        let text = String::from_utf16_lossy(units);
        let _ = GlobalUnlock(block);
        ReleaseStgMedium(&mut medium);
        let list = data.EnumFormatEtc(DATADIR_GET.0 as u32)?;
        let (mut formats, mut found) = ([FORMATETC::default(); 8], 0);
        let _ = list.Next(&mut formats, Some(&mut found));
        let formats: Vec<u16> = formats[..found as usize]
            .iter()
            .map(|f| f.cfFormat)
            .collect();
        let no_files = data.QueryGetData(&format_of(CF_HDROP.0));
        let text = text.trim_end_matches('\0');
        Ok(format!(
            "«{text}», formatos {formats:?}, archivos {:#x}",
            no_files.0
        ))
    }
}

impl IDropTarget_Impl for Zone_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        unsafe {
            println!(
                "zona, entra: {}, se permite {}",
                describe(data.ok()?)?,
                (*effect).0
            );
            *effect = DROPEFFECT_COPY;
        }
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        unsafe { *effect = DROPEFFECT_COPY };
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        println!("zona, sale");
        Ok(())
    }
    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        unsafe {
            println!(
                "zona, suelta: {} en [{}, {}]",
                describe(data.ok()?)?,
                at.x,
                at.y
            );
            *effect = DROPEFFECT_COPY;
        }
        Ok(())
    }
}

/// Drags a file, as a file manager does.
unsafe fn drag_file(window: HWND) -> Result<DROPEFFECT> {
    unsafe {
        let mut id = std::ptr::null_mut();
        SHParseDisplayName(&HSTRING::from(FILE), None, &mut id, 0, None)?;
        let data: IDataObject = SHCreateDataObject(None, Some(&[id.cast_const()]), None)?;
        ILFree(Some(id));
        let all = DROPEFFECT_COPY | DROPEFFECT_MOVE;
        SHDoDragDrop(Some(window), &data, None, all)
    }
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match message {
            WM_TIMER => look(),
            WM_LBUTTONDOWN => match drag_file(window) {
                Ok(effect) => println!("archivo soltado, efecto {}", effect.0),
                Err(error) => println!("archivo sin soltar: {:#x}", error.code().0),
            },
            WM_DROPFILES => {
                let files = HDROP(wparam.0 as *mut _);
                let (mut path, mut point) = ([0; 300], POINT::default());
                let count = DragQueryFileW(files, u32::MAX, None);
                let length = DragQueryFileW(files, 0, Some(&mut path));
                let inside = DragQueryPoint(files, &mut point).as_bool();
                DragFinish(files);
                let path = String::from_utf16_lossy(&path[..length as usize]);
                let (x, y) = (point.x, point.y);
                println!(
                    "{} recibe {count}: {path} en [{x}, {y}], dentro {inside}",
                    side()
                );
            }
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(window, message, wparam, lparam),
        }
    }
    LRESULT(0)
}

unsafe fn open(left: i32, accepts: bool) -> Result<HWND> {
    unsafe {
        let module = GetModuleHandleW(None)?.into();
        LoadLibraryW(w!("msftedit.dll"))?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: module,
            lpszClassName: w!("DragBetween"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(6 as *mut _),
            ..Default::default()
        };
        RegisterClassW(&class);
        let (width, height) = WINDOW;
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class.lpszClassName,
            w!("Arrastrar"),
            WS_POPUP | WS_VISIBLE | WS_BORDER,
            left,
            20,
            width,
            height,
            None,
            None,
            Some(module),
            None,
        )?;
        DragAcceptFiles(window, accepts);
        let multiline = WINDOW_STYLE((ES_MULTILINE | ES_NOHIDESEL) as u32);
        let add = |class: PCWSTR, text: &str, top: i32| {
            let style = WS_CHILD | WS_VISIBLE | WS_BORDER | multiline;
            let (width, text) = (width - 20, HSTRING::from(text));
            let (edge, parent) = (WINDOW_EX_STYLE(0), Some(window));
            CreateWindowExW(
                edge, class, &text, style, 10, top, width, 100, parent, None, None, None,
            )
        };
        let text = |here: &'static str, there: &'static str| match accepts {
            true => there,
            false => here,
        };
        let plain = add(w!("EDIT"), text("campo uno", "dos "), 10)?;
        let rich = add(MSFTEDIT_CLASS, text("base ", "rico"), 120)?;
        select_all(rich);
        if accepts {
            let bold = CHARFORMATW {
                cbSize: size_of::<CHARFORMATW>() as u32,
                dwMask: CFM_BOLD,
                dwEffects: CFE_BOLD,
                ..Default::default()
            };
            let (what, bold) = (WPARAM(SCF_SELECTION as usize), &raw const bold as isize);
            SendMessageW(rich, EM_SETCHARFORMAT, Some(what), Some(LPARAM(bold)));
        }
        for (field, name) in [(plain, "campo"), (rich, "enriquecido")] {
            select_all(field);
            let known = (field, name.to_owned(), text_of(field));
            FIELDS.with(|fields| fields.borrow_mut().push(known));
        }
        if !accepts {
            // A window of its own, inside this one.
            let zone = add(w!("STATIC"), "zona", 330)?;
            let target: IDropTarget = Zone.into();
            RegisterDragDrop(zone, &target)?;
        }
        SetTimer(Some(window), 1, 200, None);
        Ok(window)
    }
}

fn run() -> Result<()> {
    let is_second = std::env::args().len() > 1;
    // SAFETY: everything that is passed lasts for the whole call.
    unsafe {
        OleInitialize(None)?;
        open(if is_second { 400 } else { 20 }, is_second)?;
        let mut second = None;
        if is_second {
            println!("ventanas listas");
        } else {
            std::fs::write(FILE, "hola").expect("escribir");
            let program = std::env::current_exe().expect("programa");
            second = Some(Command::new(program).arg("second").spawn().expect("abrir"));
        }
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0) != BOOL(0) {
            let _ = TranslateMessage(&message);
            // Escape closes the first one, and with it both.
            if message.message == WM_KEYDOWN && message.wParam.0 == 27 {
                break;
            }
            DispatchMessageW(&message);
        }
        if let Some(mut second) = second {
            let _ = second.kill();
            let _ = second.wait();
            println!("adiós");
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            println!("ha fallado: {error}");
            ExitCode::FAILURE
        }
    }
}
