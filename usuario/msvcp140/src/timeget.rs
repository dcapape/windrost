//! `std::time_get`: reads dates and times.
//!
//! Adapted from `<xloctime>` of Microsoft's standard library.

use crate::call_virtual;
use crate::convert::{_Getcvt, _Getdateorder, Conversion};
use crate::crt::{Tm, between, free, text};
use crate::ctype::{Ctype, widen_text};
use crate::deleting;
use crate::ios::{Base, state};
use crate::iterator::{In, Source};
use crate::kind::{Address, Kind};
use crate::locale::{Class, Facet, Locale, category};
use crate::locinfo::{self, Info};
use crate::numget::one_of;
use crate::text::Text;
use crate::throw::allocate;

#[repr(C)]
pub struct TimeGet<K: Kind> {
    pub table: *const usize,
    _references: u64,
    /// `:Sun:Sunday:Mon:Monday...`
    days: *mut K::E,
    months: *mut K::E,
    halves: *mut K::E,
    order: i32,
    conversion: Conversion,
}

impl<K: Kind> Class for TimeGet<K> {
    const CATEGORY: i32 = 5;
    fn id() -> Address {
        K::tables().id_time_get
    }
    fn saved() -> Address {
        K::tables().sv_time_get
    }
    unsafe fn new(info: *mut Info) -> *mut Facet {
        ctor(allocate(size_of::<Self>()).cast::<Self>(), info, 0).cast()
    }
}

/// What `date_order` returns.
mod order {
    pub const NONE: i32 = 0;
    pub const DMY: i32 = 1;
    pub const MDY: i32 = 2;
    pub const YMD: i32 = 3;
    pub const YDM: i32 = 4;
}

mod slot {
    pub const DATE_ORDER: usize = 3;
    pub const TIME: usize = 4;
    pub const DATE: usize = 5;
    pub const WEEKDAY: usize = 6;
    pub const MONTH_NAME: usize = 7;
    pub const YEAR: usize = 8;
    pub const GET: usize = 9;
}

//= time_base::ctor(u64)
pub unsafe extern "C" fn base(this: *mut Facet, references: usize) -> *mut Facet {
    unsafe extern "C" {
        static vt_time_base: usize;
    }
    this.write(Facet::new(&raw const vt_time_base, references));
    this
}
//= time_base::default ctor closure()
pub unsafe extern "C" fn base_default(this: *mut Facet) {
    base(this, 0);
}
//= time_base::dtor()
pub extern "C" fn base_end(_this: *mut Facet) {}

//= time_get<E>::ctor(const _Locinfo&,u64)
pub unsafe extern "C" fn ctor<K: Kind>(
    this: *mut TimeGet<K>,
    info: *mut Info,
    references: usize,
) -> *mut TimeGet<K> {
    this.cast::<Facet>()
        .write(Facet::new(K::tables().vt_time_get.table(), references));
    init(this, info);
    this
}
//= time_get<E>::ctor(const E*,u64) | time_get<E>::ctor(const char*,u64)
pub unsafe extern "C" fn ctor_name<K: Kind>(
    this: *mut TimeGet<K>,
    name: *const u8,
    references: usize,
) -> *mut TimeGet<K> {
    Info::with(name, |info| {
        ctor(this, info, references);
    });
    this
}
//= time_get<E>::ctor(u64)
pub unsafe extern "C" fn ctor_classic<K: Kind>(
    this: *mut TimeGet<K>,
    references: usize,
) -> *mut TimeGet<K> {
    ctor_name(this, c"C".as_ptr().cast(), references)
}
//= time_get<E>::default ctor closure()
pub unsafe extern "C" fn ctor_default<K: Kind>(this: *mut TimeGet<K>) {
    ctor_classic(this, 0);
}

/// Copies a text that is already in `wchar_t`.
unsafe fn copied<K: Kind>(from: &[u16]) -> *mut K::E {
    let to = allocate((from.len() + 1) * 2).cast::<u16>();
    from.as_ptr().copy_to_nonoverlapping(to, from.len());
    to.add(from.len()).write(0);
    to.cast()
}

const HALVES: &[u8; 12] = b":AM:am:PM:pm";

/// The names in `wchar_t`, whatever the kind.
//= w: time_get<E>::_Getvals<E>(E,const time_get<E>::_Locinfo&)
//= cg: time_get<E>::_Getvals<wchar>(wchar,const time_get<E>::_Locinfo&)
pub unsafe extern "C" fn getvals<K: Kind>(this: *mut TimeGet<K>, _elem: u16, info: *mut Info) {
    (*this).conversion = _Getcvt();
    (*this).days = copied::<K>(text(locinfo::wide_days(info)));
    (*this).months = copied::<K>(text(locinfo::wide_months(info)));
    let mut halves = Text::<u16>::new();
    HALVES.iter().for_each(|&byte| halves.push(byte as u16));
    (*this).halves = copied::<K>(halves.slice());
}

//= time_get<E>::_Init(const _Locinfo&)
pub unsafe extern "C" fn init<K: Kind>(this: *mut TimeGet<K>, info: *mut Info) {
    if K::WIDE {
        getvals(this, 0, info);
    } else {
        let conversion = _Getcvt();
        (*this).days = widen_text(locinfo::days(info), &conversion);
        (*this).months = widen_text(locinfo::months(info), &conversion);
        (*this).halves = widen_text(c":AM:am:PM:pm".as_ptr().cast(), &conversion);
        (*this).conversion = conversion;
    }
    (*this).order = _Getdateorder();
}

//= time_get<E>::dtor() | time_get<E>::_Tidy()
pub unsafe extern "C" fn tidy<K: Kind>(this: *mut TimeGet<K>) {
    free((*this).days.cast());
    free((*this).months.cast());
    free((*this).halves.cast());
}
//= @time_get<E>::delete
deleting!(TimeGet, tidy, delete);

//= static u64 time_get<E>::_Getcat(const locale::facet**,const locale*)
pub unsafe extern "C" fn getcat<K: Kind>(to: *mut *const Facet, locale: *const Locale) -> usize {
    category::<TimeGet<K>>(to, locale)
}

type Ios = *mut Base;
type Iter<K> = *mut In<K>;

//= time_get<E>::date_order()
pub unsafe extern "C" fn date_order<K: Kind>(this: *mut TimeGet<K>) -> i32 {
    call_virtual!(this, slot::DATE_ORDER, fn() -> i32,)
}
//= time_get<E>::do_date_order()
pub unsafe extern "C" fn do_date_order<K: Kind>(this: *const TimeGet<K>) -> i32 {
    (*this).order
}

/// The functions that call the table.
macro_rules! gets {
    ($($name:ident = $slot:ident;)*) => { $(
        pub unsafe extern "C" fn $name<K: Kind>(
            this: *mut TimeGet<K>,
            to: Iter<K>,
            first: Iter<K>,
            last: Iter<K>,
            ios: Ios,
            state: *mut i32,
            time: *mut Tm,
        ) -> Iter<K> {
            let (mut first, mut last) = (*first, *last);
            type I<K> = Iter<K>;
            call_virtual!(
                this, slot::$slot, fn(I<K>, I<K>, I<K>, Ios, *mut i32, *mut Tm) -> I<K>,
                to, &mut first, &mut last, ios, state, time
            )
        }
    )* };
}

//= time_get<E>::get_time(in<E>,in<E>,ios_base&,int&,tm*) => get_time
//= time_get<E>::get_date(in<E>,in<E>,ios_base&,int&,tm*) => get_date
//= time_get<E>::get_weekday(in<E>,in<E>,ios_base&,int&,tm*) => get_weekday
//= time_get<E>::get_monthname(in<E>,in<E>,ios_base&,int&,tm*) => get_month_name
//= time_get<E>::get_year(in<E>,in<E>,ios_base&,int&,tm*) => get_year
gets! {
    get_time = TIME;
    get_date = DATE;
    get_weekday = WEEKDAY;
    get_month_name = MONTH_NAME;
    get_year = YEAR;
}

//= time_get<E>::get(in<E>,in<E>,ios_base&,int&,tm*,E,E)
//= time_get<E>::get(in<E>,in<E>,ios_base&,int&,tm*,char,char)
pub unsafe extern "C" fn get<K: Kind>(
    this: *mut TimeGet<K>,
    to: Iter<K>,
    first: Iter<K>,
    last: Iter<K>,
    ios: Ios,
    state: *mut i32,
    time: *mut Tm,
    letter: u8,
    modifier: u8,
) -> Iter<K> {
    let (mut first, mut last) = (*first, *last);
    type I<K> = Iter<K>;
    call_virtual!(
        this,
        slot::GET,
        fn(I<K>, I<K>, I<K>, Ios, *mut i32, *mut Tm, u8, u8) -> I<K>,
        to,
        &mut first,
        &mut last,
        ios,
        state,
        time,
        letter,
        modifier
    )
}

/// What reads the fields: what is left to read, how it went, and where they are left.
struct Reader<K: Kind> {
    this: *mut TimeGet<K>,
    first: In<K>,
    last: In<K>,
    ios: Ios,
    ctype: *mut Ctype<K>,
    state: *mut i32,
    time: *mut Tm,
}

type Field<K> = unsafe extern "C" fn(
    *mut TimeGet<K>,
    Iter<K>,
    Iter<K>,
    Iter<K>,
    Ios,
    *mut i32,
    *mut Tm,
) -> Iter<K>;

impl<K: Kind> Reader<K> {
    unsafe fn new(
        this: *mut TimeGet<K>,
        first: Iter<K>,
        last: Iter<K>,
        ios: Ios,
        state: *mut i32,
        time: *mut Tm,
    ) -> Self {
        Self {
            this,
            first: *first,
            last: *last,
            ios,
            ctype: Ctype::of((*ios).locale),
            state,
            time,
        }
    }

    fn source(&mut self) -> Source<K> {
        Source::new(&mut self.first, &mut self.last)
    }
    unsafe fn peek(&mut self) -> Option<K::E> {
        self.source().peek()
    }
    unsafe fn advance(&mut self) {
        self.source().advance();
    }
    /// The next one as a byte.
    unsafe fn byte(&mut self) -> Option<u8> {
        let elem = self.peek()?;
        Some(Ctype::narrow(self.ctype, elem))
    }
    unsafe fn accept(&mut self, byte: u8) -> bool {
        let is_it = self.byte() == Some(byte);
        if is_it {
            self.advance();
        }
        is_it
    }
    unsafe fn fail(&mut self) {
        *self.state |= state::FAIL;
    }
    unsafe fn is_good(&self) -> bool {
        *self.state == 0
    }

    unsafe fn skip_spaces(&mut self) {
        while let Some(elem) = self.peek()
            && Ctype::is_space(self.ctype, elem)
        {
            self.advance();
        }
    }

    /// A number between two others, and how many digits it had.
    unsafe fn number(&mut self, least: i32, most: i32) -> Option<(i32, i32)> {
        let width = match most {
            ..=9 => 1,
            ..=99 => 2,
            ..=999 => 3,
            _ => 4,
        };
        let mut count = 0;
        while count < width
            && let Some(elem) = self.peek()
            && Ctype::is_space(self.ctype, elem)
        {
            self.advance();
            count += 1;
        }
        let is_negative = count < width && !self.accept(b'+') && self.accept(b'-');
        let mut value = 0;
        while count < width
            && let Some(digit @ b'0'..=b'9') = self.byte()
        {
            self.advance();
            value = value * 10 + (digit - b'0') as i32;
            count += 1;
        }
        if self.peek().is_none() {
            *self.state |= state::EOF;
        }
        let value = if is_negative { -value } else { value };
        if count == 0 || !(least..=most).contains(&value) {
            self.fail();
            return None;
        }
        Some((value, count))
    }

    /// The same, for a field that is left as it is plus something.
    unsafe fn field(&mut self, least: i32, most: i32, to: *mut i32, plus: i32) {
        if let Some((value, _)) = self.number(least, most) {
            *to = value + plus;
        }
    }

    unsafe fn call(&mut self, function: Field<K>) {
        let mut next = In::new(core::ptr::null_mut());
        let (first, last) = (&raw mut self.first, &raw mut self.last);
        function(
            self.this, &mut next, first, last, self.ios, self.state, self.time,
        );
        self.first = next;
    }

    unsafe fn finish(mut self, to: Iter<K>) -> Iter<K> {
        if self.peek().is_none() {
            *self.state |= state::EOF;
        }
        self.leave(to)
    }
    unsafe fn leave(self, to: Iter<K>) -> Iter<K> {
        to.write(self.first);
        to
    }

    /// One of `:Sun:Sunday:Mon...`: which pair it is of.
    unsafe fn name(&mut self, names: *const K::E) -> Option<i32> {
        let found = one_of(&mut self.source(), text(names), false);
        if found.is_none() {
            self.fail();
        }
        found.map(|at| at as i32 / 2)
    }

    /// Reads with a format of the ones that mean others.
    unsafe fn format(&mut self, format: &[u8]) {
        let mut format = format.iter();
        while let Some(&byte) = format.next() {
            if self.peek().is_none() {
                self.fail();
                break;
            }
            match byte {
                b'%' => {
                    let letter = *format.next().unwrap_or(&b'%');
                    let mut next = In::new(core::ptr::null_mut());
                    let (first, last) = (&raw mut self.first, &raw mut self.last);
                    get(
                        self.this, &mut next, first, last, self.ios, self.state, self.time, letter,
                        0,
                    );
                    self.first = next;
                }
                b' ' => self.skip_spaces(),
                _ if self.accept(byte) => {}
                _ => {
                    self.fail();
                    break;
                }
            }
        }
        if self.peek().is_none() {
            *self.state |= state::EOF;
        }
    }

    unsafe fn is_digit(&mut self) -> Option<bool> {
        let elem = self.peek()?;
        Some(Ctype::is_digit(self.ctype, elem))
    }

    /// What there is between the parts of a date.
    unsafe fn separator(&mut self) {
        self.skip_spaces();
        if matches!(self.byte(), Some(b':' | b',' | b'/')) {
            self.advance();
        }
        self.skip_spaces();
    }

    unsafe fn day(&mut self) {
        let time = self.time;
        self.field(1, 31, &raw mut (*time).mday, 0);
    }
    unsafe fn month(&mut self) {
        let time = self.time;
        self.field(1, 12, &raw mut (*time).mon, 0);
        // Even if it was not right, it is counted from zero.
        (*time).mon -= 1;
    }
}

//= time_get<E>::do_get_time(in<E>,in<E>,ios_base&,int&,tm*)
pub unsafe extern "C" fn do_get_time<K: Kind>(
    this: *mut TimeGet<K>,
    to: Iter<K>,
    first: Iter<K>,
    last: Iter<K>,
    ios: Ios,
    state: *mut i32,
    time: *mut Tm,
) -> Iter<K> {
    let mut reader = Reader::new(this, first, last, ios, state, time);
    reader.field(0, 23, &raw mut (*time).hour, 0);
    for (most, to) in [(59, &raw mut (*time).min), (60, &raw mut (*time).sec)] {
        if reader.is_good() && reader.accept(b':') {
            reader.field(0, most, to, 0);
        } else {
            reader.fail();
        }
    }
    reader.leave(to)
}

//= time_get<E>::do_get_date(in<E>,in<E>,ios_base&,int&,tm*)
pub unsafe extern "C" fn do_get_date<K: Kind>(
    this: *mut TimeGet<K>,
    to: Iter<K>,
    first: Iter<K>,
    last: Iter<K>,
    ios: Ios,
    state: *mut i32,
    time: *mut Tm,
) -> Iter<K> {
    use order::*;
    let mut reader = Reader::new(this, first, last, ios, state, time);
    let mut order = match date_order(this) {
        NONE => MDY,
        order => order,
    };
    match reader.is_digit() {
        None => {}
        Some(false) => {
            reader.call(get_month_name);
            order = MDY;
        }
        Some(true) if order == MDY => reader.month(),
        Some(true) if order == DMY => reader.day(),
        Some(true) => reader.call(get_year),
    }
    reader.separator();
    match reader.is_digit() {
        None => {}
        // The month was already there.
        Some(false) if order == MDY => reader.fail(),
        Some(false) => {
            reader.call(get_month_name);
            if order == YDM {
                order = YMD;
            }
        }
        Some(true) if order == DMY || order == YMD => reader.month(),
        Some(true) => reader.day(),
    }
    reader.separator();
    match reader.is_digit() {
        None => reader.fail(),
        Some(false) if order != YDM => reader.fail(),
        Some(false) => reader.call(get_month_name),
        Some(true) if order == YDM => reader.month(),
        Some(true) if order == YMD => reader.day(),
        Some(true) => reader.call(get_year),
    }
    reader.finish(to)
}

//= time_get<E>::do_get_weekday(in<E>,in<E>,ios_base&,int&,tm*)
pub unsafe extern "C" fn do_get_weekday<K: Kind>(
    this: *mut TimeGet<K>,
    to: Iter<K>,
    first: Iter<K>,
    last: Iter<K>,
    ios: Ios,
    state: *mut i32,
    time: *mut Tm,
) -> Iter<K> {
    let mut reader = Reader::new(this, first, last, ios, state, time);
    if let Some(day) = reader.name((*this).days) {
        (*time).wday = day;
    }
    reader.leave(to)
}

//= time_get<E>::do_get_monthname(in<E>,in<E>,ios_base&,int&,tm*)
pub unsafe extern "C" fn do_get_month_name<K: Kind>(
    this: *mut TimeGet<K>,
    to: Iter<K>,
    first: Iter<K>,
    last: Iter<K>,
    ios: Ios,
    state: *mut i32,
    time: *mut Tm,
) -> Iter<K> {
    let mut reader = Reader::new(this, first, last, ios, state, time);
    if let Some(month) = reader.name((*this).months) {
        (*time).mon = month;
    }
    reader.leave(to)
}

/// From 69 on, two digits are of the twentieth century.
fn short_year(year: i32) -> i32 {
    if year < 69 { year + 100 } else { year }
}

//= time_get<E>::do_get_year(in<E>,in<E>,ios_base&,int&,tm*)
pub unsafe extern "C" fn do_get_year<K: Kind>(
    this: *mut TimeGet<K>,
    to: Iter<K>,
    first: Iter<K>,
    last: Iter<K>,
    ios: Ios,
    state: *mut i32,
    time: *mut Tm,
) -> Iter<K> {
    let mut reader = Reader::new(this, first, last, ios, state, time);
    match reader.number(0, 9999) {
        Some((year, ..=2)) => (*time).year = short_year(year),
        Some((year, _)) => (*time).year = year - 1900,
        None => {}
    }
    reader.leave(to)
}

//= time_get<E>::do_get(in<E>,in<E>,ios_base&,int&,tm*,E,E)
//= time_get<E>::do_get(in<E>,in<E>,ios_base&,int&,tm*,char,char)
pub unsafe extern "C" fn do_get<K: Kind>(
    this: *mut TimeGet<K>,
    to: Iter<K>,
    first: Iter<K>,
    last: Iter<K>,
    ios: Ios,
    state: *mut i32,
    time: *mut Tm,
    letter: u8,
    _modifier: u8,
) -> Iter<K> {
    *state = 0;
    let mut reader = Reader::new(this, first, last, ios, state, time);
    let tm = time;
    match letter {
        b'a' | b'A' => reader.call(get_weekday),
        b'b' | b'B' | b'h' => reader.call(get_month_name),
        b'c' => reader.format(b"%a %b %e %T %Y"),
        b'C' => {
            if let Some((century, _)) = reader.number(0, 99) {
                (*tm).year = century * 100 - 1900;
            }
        }
        b'd' | b'e' => reader.day(),
        b'D' | b'x' => reader.format(b"%m / %d / %y"),
        b'H' => reader.field(0, 23, &raw mut (*tm).hour, 0),
        b'I' => {
            if let Some((hour, _)) = reader.number(1, 12) {
                (*tm).hour = hour % 12;
            }
        }
        b'j' => reader.field(1, 366, &raw mut (*tm).yday, 0),
        b'm' => reader.field(1, 12, &raw mut (*tm).mon, -1),
        b'M' => reader.field(0, 59, &raw mut (*tm).min, 0),
        b'n' | b't' => reader.format(b" "),
        b'p' => {
            let mut halves = Text::<K::E>::new();
            for &byte in HALVES {
                halves.push(K::elem(byte));
            }
            match one_of(&mut reader.source(), halves.slice(), false) {
                Some(0 | 1) => {}
                Some(_) => (*tm).hour += 12,
                None => reader.fail(),
            }
        }
        b'r' => reader.format(b"%I : %M : %S %p"),
        b'R' => reader.format(b"%H : %M"),
        b'S' => reader.field(0, 60, &raw mut (*tm).sec, 0),
        b'T' | b'X' => reader.format(b"%H : %M : %S"),
        b'U' | b'W' => reader.field(0, 53, &raw mut (*tm).yday, 0),
        b'w' => reader.field(0, 6, &raw mut (*tm).wday, 0),
        b'y' => {
            if let Some((year, _)) = reader.number(0, 99) {
                (*tm).year = short_year(year);
            }
        }
        b'Y' => reader.field(0, 9999, &raw mut (*tm).year, -1900),
        b'%' if reader.accept(b'%') => {}
        _ => reader.fail(),
    }
    reader.finish(to)
}

//= time_get<E>::get(in<E>,in<E>,ios_base&,int&,tm*,const E*,const E*)
pub unsafe extern "C" fn get_format<K: Kind>(
    this: *mut TimeGet<K>,
    to: Iter<K>,
    first: Iter<K>,
    last: Iter<K>,
    ios: Ios,
    state: *mut i32,
    time: *mut Tm,
    format: *const K::E,
    format_end: *const K::E,
) -> Iter<K> {
    let mut reader = Reader::new(this, first, last, ios, state, time);
    let ctype = reader.ctype;
    *state = 0;
    let mut format = between(format, format_end).iter();
    while reader.is_good()
        && let Some(&elem) = format.next()
    {
        let Some(next) = reader.peek() else {
            *state = state::EOF | state::FAIL;
            break;
        };
        if Ctype::narrow(ctype, elem) != b'%' {
            if Ctype::is_space(ctype, elem) {
                reader.skip_spaces();
            } else if Ctype::lower(ctype, next) == Ctype::lower(ctype, elem) {
                reader.advance();
            } else {
                reader.fail();
            }
            continue;
        }
        let mut letters = [0; 2];
        let mut next_letter = || format.next().map(|&elem| Ctype::narrow(ctype, elem));
        match next_letter() {
            Some(modifier @ (b'E' | b'O' | b'Q' | b'#')) => {
                if let Some(letter) = next_letter() {
                    letters = [letter, modifier];
                }
            }
            Some(letter) => letters[0] = letter,
            None => {}
        }
        if letters[0] == 0 {
            *state = state::FAIL;
            break;
        }
        let mut next = In::new(core::ptr::null_mut());
        let (first, last) = (&raw mut reader.first, &raw mut reader.last);
        get(
            this, &mut next, first, last, ios, state, time, letters[0], letters[1],
        );
        reader.first = next;
    }
    reader.leave(to)
}

//= time_get<E>::_Getfmt(in<E>,in<E>,ios_base&,int&,tm*,const E*)
//= time_get<E>::_Getfmt(in<E>,in<E>,ios_base&,int&,tm*,const char*)
pub unsafe extern "C" fn getfmt<K: Kind>(
    this: *mut TimeGet<K>,
    to: Iter<K>,
    first: Iter<K>,
    last: Iter<K>,
    ios: Ios,
    state: *mut i32,
    time: *mut Tm,
    format: *const u8,
) -> Iter<K> {
    let mut reader = Reader::new(this, first, last, ios, state, time);
    reader.format(text(format));
    reader.leave(to)
}

//= time_get<E>::_Getint(in<E>&,in<E>&,int,int,int&,const ctype<E>&)
pub unsafe extern "C" fn getint<K: Kind>(
    this: *mut TimeGet<K>,
    first: Iter<K>,
    last: Iter<K>,
    least: i32,
    most: i32,
    value: *mut i32,
    ctype: *mut Ctype<K>,
) -> i32 {
    let mut state = 0;
    let mut reader = Reader {
        this,
        first: *first,
        last: *last,
        ios: core::ptr::null_mut(),
        ctype,
        state: &mut state,
        time: core::ptr::null_mut(),
    };
    reader.field(least, most, value, 0);
    reader.leave(first);
    state
}
