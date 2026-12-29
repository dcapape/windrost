//! The three kinds of character everything is made for: `char`, `wchar_t` and, for old programs,
//! `unsigned short`. The last two behave the same, but their classes have other names.

/// A character as it is stored.
pub trait Elem: Copy + Eq + Default + 'static {
    fn new(code: u32) -> Self;
    fn code(self) -> u32;
}

impl Elem for u8 {
    fn new(code: u32) -> Self {
        code as u8
    }
    fn code(self) -> u32 {
        self as u32
    }
}

impl Elem for u16 {
    fn new(code: u32) -> Self {
        code as u16
    }
    fn code(self) -> u32 {
        self as u32
    }
}

/// A character or the end of the stream: `char_traits<E>::int_type`.
pub trait Int: Copy + Eq + 'static {
    const EOF: Self;
    fn new(code: u32) -> Self;
    fn code(self) -> u32;
}

impl Int for i32 {
    const EOF: Self = -1;
    fn new(code: u32) -> Self {
        code as i32
    }
    fn code(self) -> u32 {
        self as u32
    }
}

impl Int for u16 {
    const EOF: Self = 0xFFFF;
    fn new(code: u32) -> Self {
        code as u16
    }
    fn code(self) -> u32 {
        self as u32
    }
}

pub trait Kind: Sized + 'static {
    type E: Elem;
    type I: Int;
    const WIDE: bool;
    fn tables() -> &'static Tables;

    fn elem(byte: u8) -> Self::E {
        Self::E::new(byte as u32)
    }
    fn int(elem: Self::E) -> Self::I {
        Self::I::new(elem.code())
    }
    /// The character of something that is not the end.
    fn of(int: Self::I) -> Self::E {
        Self::E::new(int.code())
    }
    fn not_eof(int: Self::I) -> Self::I {
        if int == Self::I::EOF {
            Self::I::new(0)
        } else {
            int
        }
    }
}

pub struct Narrow;
pub struct Wide;
pub struct Short;

/// Address of something of `tables.s`.
#[derive(Clone, Copy)]
pub struct Address(pub *mut u8);

// SAFETY: they are addresses of static data; whoever uses them keeps their rules.
unsafe impl Sync for Address {}

impl Address {
    pub fn table(self) -> *const usize {
        self.0.cast()
    }
}

macro_rules! tables {
    ($($name:ident)*) => {
        /// What each kind has in `tables.s`: the tables of its classes (`vt_`, `bt_`), the
        /// identifiers of its facets (`id_`) and the facets already made (`sv_`).
        pub struct Tables { $(pub $name: Address),* }
        tables!(@one NARROW "c" $($name)*);
        tables!(@one WIDE "w" $($name)*);
        tables!(@one SHORT "g" $($name)*);
    };
    (@one $static:ident $suffix:literal $($name:ident)*) => {
        static $static: Tables = {
            unsafe extern "C" {
                $(#[link_name = concat!(stringify!($name), "_", $suffix)] static mut $name: u8;)*
            }
            Tables { $($name: Address(&raw mut $name)),* }
        };
    };
}

tables! {
    vt_sbuf vt_filebuf vt_ios vt_istream vt_ostream vt_iostream
    bt_istream bt_ostream bt_iostream_in bt_iostream_out
    vt_ctype vt_codecvt vt_num_get vt_num_put vt_time_get vt_time_put
    vt_numpunct vt_collate vt_messages vt_money_get vt_money_put vt_moneypunct vt_moneypunct_intl
    id_ctype id_codecvt id_num_get id_num_put id_time_get id_time_put
    id_numpunct id_collate id_messages id_money_get id_money_put id_moneypunct id_moneypunct_intl
    sv_ctype sv_codecvt sv_num_get sv_num_put sv_time_get sv_time_put
    sv_numpunct sv_collate sv_messages sv_money_get sv_money_put sv_moneypunct sv_moneypunct_intl
}

impl Kind for Narrow {
    type E = u8;
    type I = i32;
    const WIDE: bool = false;
    fn tables() -> &'static Tables {
        &NARROW
    }
}

impl Kind for Wide {
    type E = u16;
    type I = u16;
    const WIDE: bool = true;
    fn tables() -> &'static Tables {
        &WIDE
    }
}

impl Kind for Short {
    type E = u16;
    type I = u16;
    const WIDE: bool = true;
    fn tables() -> &'static Tables {
        &SHORT
    }
}
