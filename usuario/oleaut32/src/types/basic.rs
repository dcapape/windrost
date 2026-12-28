//! La biblioteca de OLE (`stdole2.tlb`): `IUnknown`, `IDispatch` y los tipos de siempre. Casi
//! todas las demás nombran la suya. Va dentro de la DLL, así que no hace falta el archivo.

use super::library::{again, open};
use super::load::system_file;
use super::model::*;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;

pub const ID: Id = [0x30, 4, 2, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
pub const VERSION: (u16, u16) = (2, 0);
pub const FILE: &str = "stdole2.tlb";

/// Un tipo por línea: qué es, su nombre, sus características y, si tiene, su identificador,
/// seguido de aquello de lo que parte. Debajo, lo que tiene:
///
/// - `.`, un campo o una constante, con su tipo o su valor.
/// - `:`, una variable de las que van por nombre: número, nombre, tipo y características.
/// - `+`, una función: número, si se llama (1), se lee (2) o se escribe (4), características,
///   nombre, lo que devuelve y sus argumentos (nombre, tipo, características y valor).
/// - `"`, para qué sirve.
///
/// Los tipos simples van por su número (`VARENUM`).
const TYPES: &str = r#"
record GUID 10
. Data1 19
. Data2 18
. Data3 18
. Data4 17[8]
record DISPPARAMS 200
. rgvarg 12*
. rgdispidNamedArgs 3*
. cArgs 23
. cNamedArgs 23
record EXCEPINFO 200
. wCode 18
. wReserved 18
. bstrSource 8
. bstrDescription 8
. bstrHelpFile 8
. dwHelpContext 19
. pvReserved 24*
. pfnDeferredFillIn 24*
. scode 10
interface IUnknown 10 00000000-0000-0000-C000-000000000046
+ 60000000 1 1 QueryInterface 25 riid:GUID*:1 ppvObj:24**:2
+ 60000001 1 1 AddRef 19
+ 60000002 1 1 Release 19
interface IDispatch 200 00020400-0000-0000-C000-000000000046 IUnknown
+ 60010000 1 1 GetTypeInfoCount 25 pctinfo:23*:2
+ 60010001 1 1 GetTypeInfo 25 itinfo:23:1 lcid:19:1 pptinfo:24**:2
+ 60010002 1 1 GetIDsOfNames 25 riid:GUID*:1 rgszNames:16**:1 cNames:23:1 lcid:19:1 rgdispid:3*:2
+ 60010003 1 1 Invoke 25 dispidMember:3:1 riid:GUID*:1 lcid:19:1 wFlags:18:1 pdispparams:DISPPARAMS*:1 pvarResult:12*:2 pexcepinfo:EXCEPINFO*:2 puArgErr:23*:2
interface IEnumVARIANT 10 00020404-0000-0000-C000-000000000046 IUnknown
+ 60010000 1 0 Next 25 celt:19:1 rgvar:12*:1 pceltFetched:19*:2
+ 60010001 1 0 Skip 25 celt:19:1
+ 60010002 1 0 Reset 25
+ 60010003 1 0 Clone 25 ppenum:IEnumVARIANT**:2
alias OLE_COLOR 0 66504301-BE0F-101A-8BBB-00AA00300CAB 19
alias OLE_XPOS_PIXELS 10 66504302-BE0F-101A-8BBB-00AA00300CAB 3
alias OLE_YPOS_PIXELS 10 66504303-BE0F-101A-8BBB-00AA00300CAB 3
alias OLE_XSIZE_PIXELS 10 66504304-BE0F-101A-8BBB-00AA00300CAB 3
alias OLE_YSIZE_PIXELS 10 66504305-BE0F-101A-8BBB-00AA00300CAB 3
alias OLE_XPOS_HIMETRIC 10 66504306-BE0F-101A-8BBB-00AA00300CAB 3
alias OLE_YPOS_HIMETRIC 10 66504307-BE0F-101A-8BBB-00AA00300CAB 3
alias OLE_XSIZE_HIMETRIC 10 66504308-BE0F-101A-8BBB-00AA00300CAB 3
alias OLE_YSIZE_HIMETRIC 10 66504309-BE0F-101A-8BBB-00AA00300CAB 3
alias OLE_XPOS_CONTAINER 10 BF030640-9069-101B-AE2D-08002B2EC713 4
alias OLE_YPOS_CONTAINER 10 BF030641-9069-101B-AE2D-08002B2EC713 4
alias OLE_XSIZE_CONTAINER 10 BF030642-9069-101B-AE2D-08002B2EC713 4
alias OLE_YSIZE_CONTAINER 10 BF030643-9069-101B-AE2D-08002B2EC713 4
alias OLE_HANDLE 0 66504313-BE0F-101A-8BBB-00AA00300CAB 22
alias OLE_OPTEXCLUSIVE 0 6650430B-BE0F-101A-8BBB-00AA00300CAB 11
alias OLE_CANCELBOOL 0 BF030644-9069-101B-AE2D-08002B2EC713 11
alias OLE_ENABLEDEFAULTBOOL 10 BF030645-9069-101B-AE2D-08002B2EC713 11
enum OLE_TRISTATE 0 6650430A-BE0F-101A-8BBB-00AA00300CAB
. Unchecked 0
. Checked 1
. Gray 2
alias FONTNAME 10 6650430D-BE0F-101A-8BBB-00AA00300CAB 8
alias FONTSIZE 10 6650430E-BE0F-101A-8BBB-00AA00300CAB 6
alias FONTBOLD 10 6650430F-BE0F-101A-8BBB-00AA00300CAB 11
alias FONTITALIC 10 66504310-BE0F-101A-8BBB-00AA00300CAB 11
alias FONTUNDERSCORE 10 66504311-BE0F-101A-8BBB-00AA00300CAB 11
alias FONTSTRIKETHROUGH 10 66504312-BE0F-101A-8BBB-00AA00300CAB 11
interface IFont 10 BEF6E002-A874-101A-8BBA-00AA00300CAB IUnknown
" Font Object
+ 60010000 2 0 Name 25 pname:8*:a
+ 60010000 4 0 Name 25 :8:1
+ 60010002 2 0 Size 25 psize:6*:a
+ 60010002 4 0 Size 25 :6:1
+ 60010004 2 0 Bold 25 pbold:11*:a
+ 60010004 4 0 Bold 25 :11:1
+ 60010006 2 0 Italic 25 pitalic:11*:a
+ 60010006 4 0 Italic 25 :11:1
+ 60010008 2 0 Underline 25 punderline:11*:a
+ 60010008 4 0 Underline 25 :11:1
+ 6001000A 2 0 Strikethrough 25 pstrikethrough:11*:a
+ 6001000A 4 0 Strikethrough 25 :11:1
+ 6001000C 2 0 Weight 25 pweight:2*:a
+ 6001000C 4 0 Weight 25 :2:1
+ 6001000E 2 0 Charset 25 pcharset:2*:a
+ 6001000E 4 0 Charset 25 :2:1
+ 60010010 2 0 hFont 25 phfont:OLE_HANDLE*:a
+ 60010011 1 0 Clone 25 ppfont:IFont**:2
+ 60010012 1 0 IsEqual 25 pfontOther:IFont*:1
+ 60010013 1 0 SetRatio 25 cyLogical:3:1 cyHimetric:3:1
+ 60010014 1 0 AddRefHfont 25 hFont:OLE_HANDLE:1
+ 60010015 1 0 ReleaseHfont 25 hFont:OLE_HANDLE:1
dispatch Font 1000 BEF6E003-A874-101A-8BBA-00AA00300CAB
: 0 Name 8 0
: 2 Size 6 0
: 3 Bold 11 0
: 4 Italic 11 0
: 5 Underline 11 0
: 6 Strikethrough 11 0
: 7 Weight 2 0
: 8 Charset 2 0
alias IFontDisp 0 - Font
class StdFont 2 0BE35203-8F91-11CE-9DE3-00AA004BB851 Font:1 FontEvents:3 IFont:0
interface IPicture 10 7BF80980-BF32-101A-8BBB-00AA00300CAB IUnknown
" Picture Object
+ 60010000 2 0 Handle 25 phandle:OLE_HANDLE*:a
+ 60010001 2 0 hPal 25 phpal:OLE_HANDLE*:a
+ 60010002 2 0 Type 25 ptype:2*:a
+ 60010003 2 0 Width 25 pwidth:OLE_XSIZE_HIMETRIC*:a
+ 60010004 2 0 Height 25 pheight:OLE_YSIZE_HIMETRIC*:a
+ 60010005 1 0 Render 25 hdc:22:1 x:3:1 y:3:1 cx:3:1 cy:3:1 xSrc:OLE_XPOS_HIMETRIC:1 ySrc:OLE_YPOS_HIMETRIC:1 cxSrc:OLE_XSIZE_HIMETRIC:1 cySrc:OLE_YSIZE_HIMETRIC:1 prcWBounds:24*:1
+ 60010001 4 0 hPal 25 :OLE_HANDLE:1
+ 60010007 2 0 CurDC 25 phdcOut:22*:a
+ 60010008 1 0 SelectPicture 25 hdcIn:22:1 phdcOut:22*:2 phbmpOut:OLE_HANDLE*:2
+ 60010009 2 0 KeepOriginalFormat 25 pfkeep:11*:a
+ 60010009 4 0 KeepOriginalFormat 25 :11:1
+ 6001000B 1 0 PictureChanged 25
+ 6001000C 1 0 SaveAsFile 25 pstm:24*:1 fSaveMemCopy:11:1 pcbSize:3*:2
+ 6001000D 2 0 Attributes 25 pdwAttr:3*:a
+ 6001000E 1 0 SetHdc 25 hdc:OLE_HANDLE:1
dispatch Picture 1000 7BF80981-BF32-101A-8BBB-00AA00300CAB
: 0 Handle OLE_HANDLE 1
: 2 hPal OLE_HANDLE 0
: 3 Type 2 1
: 4 Width OLE_XSIZE_HIMETRIC 1
: 5 Height OLE_YSIZE_HIMETRIC 1
+ 6 1 0 Render 24 hdc:22:0 x:3:0 y:3:0 cx:3:0 cy:3:0 xSrc:OLE_XPOS_HIMETRIC:0 ySrc:OLE_YPOS_HIMETRIC:0 cxSrc:OLE_XSIZE_HIMETRIC:0 cySrc:OLE_YSIZE_HIMETRIC:0 prcWBounds:24*:0
alias IPictureDisp 0 - Picture
class StdPicture 2 0BE35204-8F91-11CE-9DE3-00AA004BB851 Picture:1 IPicture:0
enum LoadPictureConstants 0 E6C8FA08-BD9F-11D0-985E-00C04FC29993
. Default 0
. Monochrome 1
. VgaColor 2
. Color 4
module StdFunctions 0 91209AC0-60F6-11CF-9C5D-00AA00C1489E
" Functions for Standard OLE Objects
+ 60000000 1 0 LoadPicture 25 filename:12:11 widthDesired:22:31:0 heightDesired:22:31:0 flags:LoadPictureConstants:31:0 retval:IPictureDisp**:a
+ 60000001 1 0 SavePicture 25 Picture:IPictureDisp*:1 filename:8:1
dispatch FontEvents 1010 4EF6100A-AF88-11D0-9846-00C04FC29993
" Event interface for the Font object
+ 9 1 0 FontChanged 24 PropertyName:8:1
alias IFontEventsDisp 0 - FontEvents
"#;

fn wide(text: &str) -> Text {
    text.encode_utf16().collect()
}

fn hex(text: &str) -> u32 {
    u32::from_str_radix(text, 16).unwrap_or(0)
}

/// Un identificador escrito, con o sin sus llaves.
pub fn parse_id(text: &str) -> Option<Id> {
    const LENGTH: usize = 36;
    let text = text.trim_start_matches('{').trim_end_matches('}');
    let parts: Vec<&str> = text.split('-').collect();
    let [first, second, third, fourth, last] = parts[..] else {
        return None;
    };
    if text.len() != LENGTH || last.len() != 12 {
        return None;
    }
    let mut id = NO_ID;
    let half = |text| u16::from_str_radix(text, 16).ok();
    id[..4].copy_from_slice(&u32::from_str_radix(first, 16).ok()?.to_le_bytes());
    id[4..6].copy_from_slice(&half(second)?.to_le_bytes());
    id[6..8].copy_from_slice(&half(third)?.to_le_bytes());
    id[8..10].copy_from_slice(&half(fourth)?.to_be_bytes());
    let last = u64::from_str_radix(last, 16).ok()?.to_be_bytes();
    id[10..].copy_from_slice(&last[2..]);
    Some(id)
}

/// El lugar de un tipo por su nombre.
fn number(names: &[&str], name: &str) -> u32 {
    let at = names.iter().position(|&one| one == name);
    at.expect("ese tipo no está") as u32 * TYPE_SIZE
}

fn kind(names: &[&str], text: &str) -> Kind {
    if let Some(inner) = text.strip_suffix('*') {
        return Kind::Pointer(Box::new(kind(names, inner)));
    }
    if let Some((inner, count)) = text.trim_end_matches(']').split_once('[') {
        let count = count.parse().unwrap_or(0);
        return Kind::Table(Box::new(kind(names, inner)), alloc::vec![(count, 0)]);
    }
    match text.parse() {
        Ok(simple) => Kind::Simple(simple),
        Err(_) => Kind::Named(number(names, text)),
    }
}

fn function(names: &[&str], line: &str, which: u32, place: u16) -> Function {
    const INTEGER: u16 = 3;
    const STANDARD: u32 = 4;
    let mut parts = line.split(' ');
    let mut next = || parts.next().unwrap_or("0");
    let (id, how, flags, name, returns) = (next(), next(), next(), next(), next());
    let parameter = |text: &str| {
        let mut parts = text.split(':');
        let mut next = || parts.next().unwrap_or("");
        let (name, of, flags, default) = (next(), next(), next(), next());
        Parameter {
            name: (!name.is_empty()).then(|| wide(name)),
            kind: kind(names, of),
            flags: hex(flags) as u16,
            default: default
                .parse()
                .ok()
                .map(|value| Constant::Number(INTEGER, value)),
            custom: Custom::new(),
        }
    };
    Function {
        id: hex(id) as i32,
        name: Some(wide(name)),
        kind: match which {
            which::MODULE => how::FUNCTION_STATIC,
            which::DISPATCH => how::FUNCTION_DISPATCH,
            _ => how::FUNCTION_PURE,
        },
        how: hex(how),
        convention: STANDARD,
        returns: kind(names, returns),
        parameters: parts.map(parameter).collect(),
        optional: 0,
        place,
        flags: hex(flags),
        help: Help::default(),
        library: None,
        entry: None,
        custom: Custom::new(),
    }
}

/// Las del módulo, con la función de `oleaut32` que hace cada una.
const ENTRIES: [(&str, &str); 2] = [
    ("Loads a picture from a file", "OleLoadPictureFileEx"),
    ("Saves a picture to a file", "OleSavePictureFile"),
];
const TOPIC: u32 = 10101;

fn build() -> Library {
    const SLOT: u16 = 4;
    let is_type = |line: &&str| !line.starts_with(['.', ':', '+', '"']);
    let lines = || TYPES.trim().lines();
    let names: Vec<&str> = lines()
        .filter(is_type)
        .filter_map(|line| line.split(' ').nth(1))
        .collect();
    let mut library = Library::new(SYSTEM_32);
    let mut types: Vec<Type> = Vec::new();
    for line in lines() {
        if is_type(&line) {
            let mut parts = line.split(' ');
            let mut next = || parts.next().unwrap_or("0");
            let (word, name, flags, id) = (next(), next(), next(), next());
            let which = match word {
                "enum" => which::ENUM,
                "record" => which::RECORD,
                "module" => which::MODULE,
                "interface" => which::INTERFACE,
                "dispatch" => which::DISPATCH,
                "class" => which::CLASS,
                _ => which::ALIAS,
            };
            let mut one = Type::new(wide(name), which);
            one.flags = hex(flags);
            one.id = parse_id(id).unwrap_or(NO_ID);
            one.size = SLOT as u32;
            let base = |text: &str| {
                let (name, flags) = text.split_once(':').unwrap_or((text, "0"));
                Base {
                    number: number(&names, name),
                    flags: hex(flags),
                    custom: Custom::new(),
                }
            };
            match which {
                which::ALIAS => one.alias = parts.next().map(|text| kind(&names, text)),
                which::DISPATCH => one.bases = alloc::vec![base("IDispatch")],
                which::MODULE => {
                    (one.size, one.align) = (2, 1);
                    one.library = Some(wide("oleaut32.dll"));
                    one.help.topic = TOPIC;
                }
                _ => one.bases = parts.map(base).collect(),
            }
            if let (which::INTERFACE, Some(base)) = (which, one.bases.first()) {
                one.table_size = types[(base.number / TYPE_SIZE) as usize].table_size;
            }
            types.push(one);
            continue;
        }
        let Some(one) = types.last_mut() else {
            continue;
        };
        let rest = &line[2..];
        let mut parts = rest.split(' ');
        let mut next = || parts.next().unwrap_or("0");
        let count = one.variables.len();
        let mut add = |id, name, kind, storage, place, flags| {
            one.variables.push(Variable {
                id,
                name: Some(wide(name)),
                kind,
                storage,
                place,
                flags,
                help: Help::default(),
                custom: Custom::new(),
            })
        };
        const FIRST_MEMBER: i32 = 0x4000_0000;
        let id = FIRST_MEMBER + count as i32;
        match &line[..1] {
            "\"" => one.help.text = Some(wide(rest)),
            "+" => {
                let mut new = function(&names, rest, one.which, one.table_size);
                if one.which == which::INTERFACE {
                    one.table_size += SLOT;
                }
                if one.which == which::MODULE {
                    new.place = 0;
                    let (text, entry) = ENTRIES[one.functions.len()];
                    new.help.text = Some(wide(text));
                    new.help.topic = TOPIC;
                    new.entry = Some(Entry::Name(wide(entry)));
                }
                one.functions.push(new);
            }
            "." if one.which == which::ENUM => {
                const INTEGER: u16 = 3;
                const MACHINE_INTEGER: u16 = 22;
                let (name, value) = (next(), next().parse().unwrap_or(0));
                let value = Place::Constant(Constant::Number(INTEGER, value));
                let kind = Kind::Simple(MACHINE_INTEGER);
                add(id, name, kind, how::CONSTANT, value, 0);
            }
            "." => {
                let (name, of) = (next(), next());
                let place = Place::Offset(0);
                add(id, name, kind(&names, of), how::IN_INSTANCE, place, 0);
            }
            _ => {
                let (id, name, of, flags) = (next(), next(), next(), next());
                let storage = how::VARIABLE_DISPATCH;
                let (id, flags) = (hex(id) as i32, hex(flags));
                add(id, name, kind(&names, of), storage, Place::Offset(0), flags);
            }
        }
    }
    library.name = Some(wide("stdole"));
    library.id = ID;
    library.version = VERSION;
    // `LIBFLAG_FHASDISKIMAGE`.
    library.flags = 8;
    library.help.text = Some(wide("OLE Automation"));
    library.dispatch = Some(number(&names, "IDispatch"));
    library.types = types.into_iter().map(Arc::new).collect();
    super::write::count_names(&mut library);
    library
}

/// Se hace la primera vez que alguien la nombra, y ya no se suelta.
pub fn get() -> u64 {
    static KNOWN: Lock<u64> = Lock::new(0);
    let mut known = KNOWN.lock();
    if *known == 0 {
        *known = open(build(), system_file(FILE));
    }
    // SAFETY: la referencia guardada no se suelta nunca.
    unsafe { again(*known) }
}
