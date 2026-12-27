//! Calendario (`SysMonthCal32`): uno o varios meses, con el día o los días elegidos. Al pulsar
//! en el título se pasa a ver el año, la década y el siglo.

use crate::base::{
    Control, Header, client, contains, dispatch, has_focus, is_enabled, is_pressed, notify_to,
    redraw, shared, state, style_of,
};
use crate::dates::{
    self, FIRST_DAY, LAST_DAY, SystemTime, date_of, day_in, day_of, from_day, locale, month_length,
    weekday,
};
use crate::draw::{
    Direction, chevron, fill, font_or_default, format, frame, measure, measuring, paint, text,
    theme,
};
use crate::native::*;
use alloc::vec::Vec;
use core::ops::RangeInclusive;

pub mod mcm {
    pub const GET_CURRENT: u32 = 0x1001;
    pub const SET_CURRENT: u32 = 0x1002;
    pub const GET_MOST: u32 = 0x1003;
    pub const SET_MOST: u32 = 0x1004;
    pub const GET_SELECTION: u32 = 0x1005;
    pub const SET_SELECTION: u32 = 0x1006;
    pub const GET_MONTHS: u32 = 0x1007;
    pub const SET_STATES: u32 = 0x1008;
    pub const GET_MINIMUM: u32 = 0x1009;
    pub const SET_COLOR: u32 = 0x100A;
    pub const GET_COLOR: u32 = 0x100B;
    pub const SET_TODAY: u32 = 0x100C;
    pub const GET_TODAY: u32 = 0x100D;
    pub const HIT_TEST: u32 = 0x100E;
    pub const SET_FIRST_WEEKDAY: u32 = 0x100F;
    pub const GET_FIRST_WEEKDAY: u32 = 0x1010;
    pub const GET_RANGE: u32 = 0x1011;
    pub const SET_RANGE: u32 = 0x1012;
    pub const GET_DELTA: u32 = 0x1013;
    pub const SET_DELTA: u32 = 0x1014;
    pub const GET_TODAY_WIDTH: u32 = 0x1015;
    pub const GET_VIEW: u32 = 0x1016;
    pub const GET_COUNT: u32 = 0x1017;
    pub const GET_GRID: u32 = 0x1018;
    pub const GET_ID: u32 = 0x101B;
    pub const SET_ID: u32 = 0x101C;
    pub const SIZE_TO_MINIMUM: u32 = 0x101D;
    pub const SET_BORDER: u32 = 0x101E;
    pub const GET_BORDER: u32 = 0x101F;
    pub const SET_VIEW: u32 = 0x1020;
}

mod style {
    pub const DAY_STATES: u32 = 0x1;
    pub const MULTIPLE: u32 = 0x2;
    pub const WEEK_NUMBERS: u32 = 0x4;
    pub const NO_TODAY_CIRCLE: u32 = 0x8;
    pub const NO_TODAY: u32 = 0x10;
    pub const NO_TRAILING: u32 = 0x40;
    pub const SHORT_DAYS: u32 = 0x80;
    pub const QUIET_MOVES: u32 = 0x100;
}

pub mod mcn {
    pub const SELECT: i32 = -746;
    pub const GET_STATES: i32 = -747;
    pub const CHANGED: i32 = -749;
    pub const VIEW_CHANGED: i32 = -750;
}

/// Límites de un intervalo (`GDTR_MIN` y `GDTR_MAX`).
pub const LIMITED_BELOW: u32 = 1;
pub const LIMITED_ABOVE: u32 = 2;

/// Los que caben como mucho.
const MOST_PANELS: i32 = 12;
/// Filas de semanas de un mes.
const WEEKS: i32 = 6;
const REPEAT: u64 = 1;

/// Lo que se ve de una vez.
#[derive(Clone, Copy, PartialEq)]
enum View {
    Month,
    Year,
    Decade,
    Century,
}

impl View {
    fn from(number: u32) -> Option<Self> {
        [Self::Month, Self::Year, Self::Decade, Self::Century]
            .into_iter()
            .nth(number as usize)
    }

    /// Los meses que se avanzan al pasar de página.
    fn months(self) -> i32 {
        match self {
            Self::Month => 1,
            Self::Year => 12,
            Self::Decade => 120,
            Self::Century => 1200,
        }
    }
}

/// Los colores que se pueden cambiar, en su orden.
const COLORS: [u32; 6] = [
    theme::WINDOW,
    theme::TEXT,
    theme::WINDOW,
    theme::TEXT,
    theme::WINDOW,
    theme::TEXT_FAINT,
];

struct Calendar {
    /// A quién se avisa. Si el calendario es una ventana suelta no es la que la contiene.
    target: u64,
    font: u64,
    /// La misma letra, en negrita. Es del control.
    bold: u64,
    /// De 0, lunes, a 6; y si lo ha puesto el programa.
    first_weekday: i32,
    is_own_first: bool,
    /// El día de hoy, si lo ha puesto el programa.
    today: Option<i32>,
    lowest: Option<i32>,
    highest: Option<i32>,
    /// Lo elegido, los dos días incluidos.
    start: i32,
    end: i32,
    /// Por dónde se empezó a elegir.
    anchor: i32,
    most: i32,
    /// El primer mes que se ve: `año * 12 + mes - 1`.
    month: i32,
    view: View,
    /// Cuántos meses se avanzan, o cero para los que se vean.
    delta: i32,
    colors: [u32; 6],
    /// Los días en negrita de cada mes que se ve, un bit por día.
    states: Vec<u32>,
    id: u32,
    border: i32,
    hot: Hit,
    /// La flecha pulsada, si es la de avanzar.
    pressed: Option<bool>,
    is_dragging: bool,
}

/// Qué hay en un punto.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    Nowhere,
    Back,
    Previous,
    Next,
    Title(i32),
    /// Un día y su mes, contado desde el que se ve primero.
    Day(i32, i32),
    /// Un mes, un año o una década: el mes por el que empieza.
    Group(i32),
    Weekday(i32),
    /// El primer día de la semana.
    Week(i32),
    Today,
}

/// Medidas, que dependen de la letra.
#[derive(Clone, Copy)]
struct Sizes {
    cell: Point,
    title: i32,
    /// La columna de los números de semana, si está.
    weeks: i32,
    /// La línea de hoy, si está.
    today: i32,
    /// Un mes entero.
    panel: Point,
    border: i32,
}

/// `NMSELCHANGE`.
#[repr(C)]
struct Selected {
    header: Header,
    start: SystemTime,
    end: SystemTime,
}

/// `NMDAYSTATE`.
#[repr(C)]
struct States {
    header: Header,
    start: SystemTime,
    count: i32,
    months: *mut u32,
}

/// `NMVIEWCHANGE`.
#[repr(C)]
struct Viewed {
    header: Header,
    old: u32,
    new: u32,
}

/// `MCHITTESTINFO`. Los programas antiguos no conocen el final.
#[repr(C)]
struct HitInfo {
    size: u32,
    at: Point,
    hit: u32,
    time: SystemTime,
    area: Rect,
    offset: i32,
    row: i32,
    column: i32,
}

/// `MCGRIDINFO`.
#[repr(C)]
struct Grid {
    size: u32,
    part: u32,
    flags: u32,
    calendar: i32,
    row: i32,
    column: i32,
    selected: i32,
    start: SystemTime,
    end: SystemTime,
    area: Rect,
    name: *mut u16,
    name_size: usize,
}

pub unsafe extern "system" fn procedure(window: u64, message: u32, w: u64, l: u64) -> u64 {
    unsafe { dispatch::<Calendar>(window, message, w, l) }
}

fn month_of(day: i32) -> i32 {
    let (year, month, _) = date_of(day);
    year * 12 + month - 1
}

/// El primer día de un mes contado como `month`.
fn month_start(month: i32) -> i32 {
    day_of(month.div_euclid(12), month.rem_euclid(12) + 1, 1)
}

fn wide_text(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

impl Calendar {
    fn range(&self) -> RangeInclusive<i32> {
        self.lowest.unwrap_or(FIRST_DAY)..=self.highest.unwrap_or(LAST_DAY)
    }

    fn clamped(&self, day: i32) -> i32 {
        let range = self.range();
        day.clamp(*range.start(), *range.end().max(range.start()))
    }

    fn today(&self) -> i32 {
        self.today.unwrap_or_else(|| day_in(&dates::now()))
    }

    fn today_text(&self) -> Vec<u16> {
        let mut text = wide_text("Hoy: ");
        text.extend(dates::written(
            self.today(),
            &dates::info(locale::SHORT_DATE),
        ));
        text
    }

    fn sizes(&self, style: u32) -> Sizes {
        let border = self.border;
        measuring(self.font, |context| {
            let line = measure(context, &wide_text("0")).y;
            let names = (0..7).map(|day| measure(context, &weekday_name(day, style)).x);
            let widest = names.chain([measure(context, &wide_text("00")).x]).max();
            let cell = Point {
                x: widest.unwrap_or(0) + 8,
                y: line + 4,
            };
            let weeks = match style & style::WEEK_NUMBERS {
                0 => 0,
                _ => cell.x,
            };
            let title = line + 12;
            let today = match style & style::NO_TODAY {
                0 => line + 10,
                _ => 0,
            };
            Sizes {
                cell,
                title,
                weeks,
                today,
                panel: Point {
                    x: cell.x * 7 + weeks + 2 * border,
                    y: title + cell.y * (WEEKS + 1) + 2 * border,
                },
                border,
            }
        })
    }

    /// Cuántos meses caben, a lo ancho y a lo alto.
    fn shape(&self, area: &Rect, sizes: &Sizes) -> (i32, i32) {
        let across = (area.width() / sizes.panel.x).clamp(1, MOST_PANELS);
        let down = (area.height() - sizes.today) / sizes.panel.y;
        (across, down.clamp(1, (MOST_PANELS / across).max(1)))
    }

    /// El sitio de un mes, sin el borde.
    fn panel(&self, area: &Rect, sizes: &Sizes, at: i32) -> Rect {
        let (across, _) = self.shape(area, sizes);
        // Todos juntos van en medio.
        let left = ((area.width() - across * sizes.panel.x) / 2).max(0);
        Rect::sized(
            left + at % across * sizes.panel.x + sizes.border,
            at / across * sizes.panel.y + sizes.border,
            sizes.panel.x - 2 * sizes.border,
            sizes.panel.y - 2 * sizes.border,
        )
    }

    /// El mes por el que empieza lo que se ve en un sitio.
    fn first_of(&self, at: i32) -> i32 {
        let step = self.view.months();
        self.month.div_euclid(step) * step + at * step
    }

    /// El día de la primera casilla de un mes.
    fn grid_start(&self, month: i32) -> i32 {
        let first = month_start(month);
        first - (weekday(first) - self.first_weekday).rem_euclid(7)
    }

    /// Si el programa quiere el día en negrita.
    fn is_bold(&self, day: i32) -> bool {
        // La lista empieza por el mes anterior al primero que se ve, que asoma.
        let at = month_of(day) - self.month + 1;
        let (_, _, date) = date_of(day);
        let bits = usize::try_from(at).ok().and_then(|at| self.states.get(at));
        bits.is_some_and(|bits| bits >> (date - 1) & 1 != 0)
    }
}

fn weekday_name(day: i32, style: u32) -> Vec<u16> {
    let kind = match style & style::SHORT_DAYS {
        0 => locale::SHORT_DAYS,
        _ => locale::SHORTEST_DAYS,
    };
    dates::info(kind + day as u32)
}

/// Cuántos meses se ven.
fn count_panels(window: u64) -> i32 {
    state::<Calendar>(window).map_or(1, |calendar| {
        let sizes = calendar.sizes(style_of(window));
        let (across, down) = calendar.shape(&client(window), &sizes);
        across * down
    })
}

/// La flecha de retroceder y la de avanzar, en las esquinas de arriba.
fn arrow_places(calendar: &Calendar, area: &Rect, sizes: &Sizes) -> [Rect; 2] {
    let (across, _) = calendar.shape(area, sizes);
    let (first, last) = (
        calendar.panel(area, sizes, 0),
        calendar.panel(area, sizes, across - 1),
    );
    [
        Rect::sized(first.left, first.top, sizes.title, sizes.title),
        Rect::sized(last.right - sizes.title, last.top, sizes.title, sizes.title),
    ]
}

fn day_place(panel: &Rect, sizes: &Sizes, row: i32, column: i32) -> Rect {
    Rect::sized(
        panel.left + sizes.weeks + column * sizes.cell.x,
        panel.top + sizes.title + (row + 1) * sizes.cell.y,
        sizes.cell.x,
        sizes.cell.y,
    )
}

/// Un mes, un año o una década, en una rejilla de cuatro por tres.
fn group_place(panel: &Rect, sizes: &Sizes, at: i32) -> Rect {
    let top = panel.top + sizes.title;
    let (width, height) = (panel.width() / 4, (panel.bottom - top) / 3);
    let (left, top) = (panel.left + at % 4 * width, top + at / 4 * height);
    Rect::sized(left, top, width, height)
}

/// El mes por el que empieza una de las doce casillas, y si es de las que asoman.
fn group_month(view: View, first: i32, at: i32) -> (i32, bool) {
    match view {
        View::Month | View::Year => (first + at, false),
        // Una de antes y otra de después.
        _ => {
            let unit = view.months() / 10;
            (first + (at - 1) * unit, at == 0 || at == 11)
        }
    }
}

/// El sitio de la línea de hoy.
fn today_place(calendar: &Calendar, area: &Rect, sizes: &Sizes) -> Rect {
    let (_, down) = calendar.shape(area, sizes);
    let top = down * sizes.panel.y;
    let panel = calendar.panel(area, sizes, 0);
    Rect::sized(panel.left, top, area.width() - 2 * panel.left, sizes.today)
}

fn hit(window: u64, x: i32, y: i32) -> Hit {
    let Some(calendar) = state::<Calendar>(window) else {
        return Hit::Nowhere;
    };
    let (area, style) = (client(window), style_of(window));
    if !contains(&area, x, y) {
        return Hit::Nowhere;
    }
    let sizes = calendar.sizes(style);
    let [previous, next] = arrow_places(calendar, &area, &sizes);
    if contains(&previous, x, y) {
        return Hit::Previous;
    }
    if contains(&next, x, y) {
        return Hit::Next;
    }
    if contains(&today_place(calendar, &area, &sizes), x, y) {
        return Hit::Today;
    }
    let (across, down) = calendar.shape(&area, &sizes);
    let count = across * down;
    let Some(at) = (0..count).find(|&at| contains(&calendar.panel(&area, &sizes, at), x, y)) else {
        return Hit::Back;
    };
    let panel = calendar.panel(&area, &sizes, at);
    if y < panel.top + sizes.title {
        return Hit::Title(at);
    }
    let first = calendar.first_of(at);
    if calendar.view != View::Month {
        let found = (0..12).find(|&at| contains(&group_place(&panel, &sizes, at), x, y));
        return found.map_or(Hit::Back, |at| {
            Hit::Group(group_month(calendar.view, first, at).0)
        });
    }
    let row = (y - panel.top - sizes.title) / sizes.cell.y - 1;
    let column = (x - panel.left - sizes.weeks).div_euclid(sizes.cell.x);
    let start = calendar.grid_start(first) + row * 7;
    match (row, column) {
        (-1, 0..7) => Hit::Weekday((column + calendar.first_weekday) % 7),
        (0..WEEKS, 0..7) => match shown_day(style, at, count, first, start + column) {
            true => Hit::Day(start + column, at),
            false => Hit::Back,
        },
        (0..WEEKS, ..0) => Hit::Week(start),
        _ => Hit::Back,
    }
}

/// Si un día se ve en un mes: los de otros solo asoman por delante del primero y por detrás
/// del último.
fn shown_day(style: u32, at: i32, count: i32, month: i32, day: i32) -> bool {
    if !(FIRST_DAY..=LAST_DAY).contains(&day) {
        return false;
    }
    let shows_others = style & style::NO_TRAILING == 0;
    match month_of(day) - month {
        0 => true,
        ..0 => shows_others && at == 0,
        _ => shows_others && at == count - 1,
    }
}

/// Avisa a quien usa el calendario.
fn tell<T>(window: u64, code: i32, data: &mut T) {
    if let Some(target) = state::<Calendar>(window).map(|calendar| calendar.target) {
        notify_to(target, window, code, data);
    }
}

fn tell_selection(window: u64, code: i32) {
    let Some(calendar) = state::<Calendar>(window) else {
        return;
    };
    let mut selected = Selected {
        header: Header::default(),
        start: from_day(calendar.start),
        end: from_day(calendar.end),
    };
    if style_of(window) & style::MULTIPLE == 0 {
        selected.end = [0; 8];
    }
    tell(window, code, &mut selected);
}

/// Pregunta qué días van en negrita.
fn ask_states(window: u64) {
    if style_of(window) & style::DAY_STATES == 0 {
        return;
    }
    let count = count_panels(window) + 2;
    let Some(calendar) = state::<Calendar>(window) else {
        return;
    };
    let mut months = alloc::vec![0u32; count as usize];
    let mut states = States {
        header: Header::default(),
        start: from_day(month_start(calendar.month - 1)),
        count,
        months: months.as_mut_ptr(),
    };
    tell(window, mcn::GET_STATES, &mut states);
    let given = states.months;
    if let Some(calendar) = state::<Calendar>(window) {
        // SAFETY: el programa los pone en la lista o da otra suya, igual de larga.
        calendar.states = unsafe { core::slice::from_raw_parts(given, count as usize) }.to_vec();
    }
}

/// Pasa a que el primer mes sea otro.
fn show_month(window: u64, month: i32) {
    let Some(calendar) = state::<Calendar>(window) else {
        return;
    };
    let range = calendar.range();
    let month = month.clamp(month_of(*range.start()), month_of(*range.end()));
    if month == calendar.month {
        return;
    }
    calendar.month = month;
    ask_states(window);
    redraw(window);
}

/// Avanza o retrocede los meses que haga falta para que se vea un día.
fn reveal(window: u64, day: i32) {
    let count = count_panels(window);
    let Some(first) = state::<Calendar>(window).map(|calendar| calendar.month) else {
        return;
    };
    let month = month_of(day);
    if month < first {
        show_month(window, month);
    } else if month >= first + count {
        show_month(window, month - count + 1);
    }
}

/// Cambia lo elegido. Dice si era otra cosa.
fn select(window: u64, start: i32, end: i32) -> bool {
    let Some(calendar) = state::<Calendar>(window) else {
        return false;
    };
    let is_changed = (calendar.start, calendar.end) != (start, end);
    (calendar.start, calendar.end) = (start, end);
    if is_changed {
        redraw(window);
    }
    is_changed
}

/// El usuario elige un día, o hasta un día si está extendiendo.
fn pick(window: u64, day: i32, extends: bool) {
    let Some(calendar) = state::<Calendar>(window) else {
        return;
    };
    let day = calendar.clamped(day);
    let (start, end) = match extends && style_of(window) & style::MULTIPLE != 0 {
        true => {
            // Como mucho, los que diga el programa.
            let reach = calendar.most - 1;
            let day = day.clamp(calendar.anchor - reach, calendar.anchor + reach);
            (day.min(calendar.anchor), day.max(calendar.anchor))
        }
        false => {
            calendar.anchor = day;
            (day, day)
        }
    };
    if select(window, start, end) {
        reveal(window, day);
        tell_selection(window, mcn::CHANGED);
    }
}

/// El mismo día, unos meses después.
fn add_months(day: i32, months: i32) -> i32 {
    let (_, _, date) = date_of(day);
    let month = (month_of(day) + months).clamp(month_of(FIRST_DAY), month_of(LAST_DAY));
    let (year, number) = (month.div_euclid(12), month.rem_euclid(12) + 1);
    let day = day_of(year, number, date.min(month_length(year, number)));
    day.clamp(FIRST_DAY, LAST_DAY)
}

/// Una de las flechas.
fn turn(window: u64, forward: bool) {
    let count = count_panels(window);
    let style = style_of(window);
    let Some(calendar) = state::<Calendar>(window) else {
        return;
    };
    let amount = match (calendar.view, calendar.delta) {
        (View::Month, 0) => count,
        (View::Month, delta) => delta,
        (view, _) => view.months() * count,
    };
    let amount = if forward { amount } else { -amount };
    let (start, end, is_days) = (calendar.start, calendar.end, calendar.view == View::Month);
    show_month(window, calendar.month + amount);
    // Lo elegido va con el mes, si el programa no pide que se quede.
    if is_days && style & style::QUIET_MOVES == 0 {
        let Some(calendar) = state::<Calendar>(window) else {
            return;
        };
        let new = calendar.clamped(add_months(start, amount));
        let last = calendar.clamped(new + end - start);
        calendar.anchor = new;
        if select(window, new, last) {
            tell_selection(window, mcn::CHANGED);
        }
    }
}

fn change_view(window: u64, view: View) {
    let Some(calendar) = state::<Calendar>(window) else {
        return;
    };
    let old = core::mem::replace(&mut calendar.view, view);
    if old == view {
        return;
    }
    redraw(window);
    let mut viewed = Viewed {
        header: Header::default(),
        old: old as u32,
        new: view as u32,
    };
    tell(window, mcn::VIEW_CHANGED, &mut viewed);
}

fn press(window: u64, at: Hit, extends: bool) {
    const FIRST_MS: u32 = 400;
    let Some(calendar) = state::<Calendar>(window) else {
        return;
    };
    match at {
        Hit::Previous | Hit::Next => {
            let forward = at == Hit::Next;
            calendar.pressed = Some(forward);
            // SAFETY: no llevan punteros.
            unsafe {
                SetCapture(window);
                SetTimer(window, REPEAT, FIRST_MS, 0);
            }
            turn(window, forward);
        }
        Hit::Title(_) => {
            if let Some(view) = View::from(calendar.view as u32 + 1) {
                change_view(window, view);
            }
        }
        Hit::Group(month) => {
            let view = View::from((calendar.view as u32).saturating_sub(1));
            show_month(window, month);
            change_view(window, view.unwrap_or(View::Month));
        }
        Hit::Day(day, _) if calendar.range().contains(&day) => {
            calendar.is_dragging = true;
            // SAFETY: no lleva punteros.
            unsafe { SetCapture(window) };
            pick(window, day, extends);
        }
        Hit::Today => {
            let today = calendar.today();
            if !calendar.range().contains(&today) {
                return;
            }
            change_view(window, View::Month);
            pick(window, today, false);
            reveal(window, today);
            tell_selection(window, mcn::SELECT);
        }
        _ => {}
    }
}

fn press_key(window: u64, key: u64) {
    let (extends, control) = (is_pressed(key::SHIFT), is_pressed(key::CONTROL));
    let Some(calendar) = state::<Calendar>(window) else {
        return;
    };
    // El extremo que se mueve al extender.
    let day = match calendar.anchor == calendar.start {
        true => calendar.end,
        false => calendar.start,
    };
    if calendar.view != View::Month {
        let step = calendar.view.months() / if calendar.view == View::Year { 12 } else { 10 };
        let month = match key {
            key::LEFT => calendar.month - step,
            key::RIGHT => calendar.month + step,
            key::UP if !control => calendar.month - 4 * step,
            key::DOWN if !control => calendar.month + 4 * step,
            key::PAGE_UP => calendar.month - calendar.view.months(),
            key::PAGE_DOWN => calendar.month + calendar.view.months(),
            key::RETURN | key::SPACE | key::DOWN => {
                return press(window, Hit::Group(calendar.month), false);
            }
            key::UP => return press(window, Hit::Title(0), false),
            _ => return,
        };
        return show_month(window, month);
    }
    let (_, _, date) = date_of(day);
    let start_of_month = day - date + 1;
    let new = match key {
        key::LEFT => day - 1,
        key::RIGHT => day + 1,
        key::UP if control => return press(window, Hit::Title(0), false),
        key::UP => day - 7,
        key::DOWN => day + 7,
        key::PAGE_UP => add_months(day, if control { -12 } else { -1 }),
        key::PAGE_DOWN => add_months(day, if control { 12 } else { 1 }),
        key::HOME => start_of_month,
        key::END => add_months(start_of_month, 1) - 1,
        key::RETURN => return tell_selection(window, mcn::SELECT),
        _ => return,
    };
    pick(window, new, extends);
}

/// El número de una semana, según lo que diga el idioma.
fn week_number(start: i32) -> i32 {
    let week_start = |day: i32| day - (day - start).rem_euclid(7);
    let (first, year_of) = match dates::digit(locale::FIRST_WEEK) {
        // La primera entera, la primera con cuatro días o la que tenga el 1 de enero.
        1 => (7, start),
        2 => (4, start + 3),
        _ => (1, start + 6),
    };
    let (year, ..) = date_of(year_of);
    (start - week_start(day_of(year, 1, first))) / 7 + 1
}

fn title_of(calendar: &Calendar, at: i32) -> Vec<u16> {
    const YEAR_MONTH: u32 = 0x1006;
    let first = calendar.first_of(at);
    let year = first.div_euclid(12);
    match calendar.view {
        View::Month => dates::written(month_start(first), &dates::info(YEAR_MONTH)),
        View::Year => wide_text(&alloc::format!("{year}")),
        View::Decade => wide_text(&alloc::format!("{year}-{}", year + 9)),
        View::Century => wide_text(&alloc::format!("{year}-{}", year + 99)),
    }
}

fn group_name(view: View, month: i32) -> Vec<u16> {
    let year = month.div_euclid(12);
    match view {
        View::Century => wide_text(&alloc::format!("{year}-\n{}", year + 9)),
        View::Decade => wide_text(&alloc::format!("{year}")),
        _ => dates::info(locale::SHORT_MONTHS + month.rem_euclid(12) as u32),
    }
}

const CENTERED: u32 = format::CENTER | format::MIDDLE | format::ONE_LINE | format::NO_PREFIX;

fn draw_days(window: u64, context: u64, panel: &Rect, sizes: &Sizes, at: i32, count: i32) {
    let Some(calendar) = state::<Calendar>(window) else {
        return;
    };
    let style = style_of(window);
    let [_, plain, _, _, _, faint] = calendar.colors;
    let month = calendar.first_of(at);
    let start = calendar.grid_start(month);
    let today = calendar.today();
    let enabled = is_enabled(window);
    for column in 0..7 {
        let place = day_place(panel, sizes, -1, column);
        let name = weekday_name((calendar.first_weekday + column) % 7, style);
        text(context, &name, &place, CENTERED, plain);
    }
    let line = panel.top + sizes.title + sizes.cell.y - 1;
    let rule = Rect::new(panel.left + sizes.weeks, line, panel.right, line + 1);
    fill(context, &rule, theme::LINE);
    for row in 0..WEEKS {
        let first = start + row * 7;
        let shows = |column: i32| shown_day(style, at, count, month, first + column);
        if sizes.weeks > 0 && (0..7).any(shows) {
            let place = Rect::sized(
                panel.left,
                day_place(panel, sizes, row, 0).top,
                sizes.weeks,
                sizes.cell.y,
            );
            let number = wide_text(&alloc::format!("{}", week_number(first)));
            text(context, &number, &place, CENTERED, faint);
        }
        for column in (0..7).filter(|&column| shows(column)) {
            let day = first + column;
            let place = day_place(panel, sizes, row, column);
            let is_other = month_of(day) != month;
            let is_chosen = (calendar.start..=calendar.end).contains(&day);
            if is_chosen {
                fill(context, &place, theme::PRESSED);
                if has_focus(window) || style & ws::CHILD == 0 {
                    frame(context, &place, theme::ACCENT);
                }
            } else if matches!(calendar.hot, Hit::Day(hot, _) if hot == day) && enabled {
                fill(context, &place, theme::HOT);
            }
            if day == today && style & style::NO_TODAY_CIRCLE == 0 {
                frame(context, &place, theme::ACCENT);
            }
            let color = match enabled && !is_other && calendar.range().contains(&day) {
                true => plain,
                false => faint,
            };
            let number = wide_text(&alloc::format!("{}", date_of(day).2));
            let is_bold = calendar.is_bold(day) && calendar.bold != 0;
            // SAFETY: son letras que existen, y se vuelve a la de antes.
            unsafe {
                let old = match is_bold {
                    true => SelectObject(context, calendar.bold),
                    false => 0,
                };
                text(context, &number, &place, CENTERED, color);
                if is_bold {
                    SelectObject(context, old);
                }
            }
        }
    }
}

fn draw(window: u64, context: u64, area: &Rect) {
    let Some(calendar) = state::<Calendar>(window) else {
        return;
    };
    let style = style_of(window);
    let sizes = calendar.sizes(style);
    let [back, plain, title_back, title_color, month_back, faint] = calendar.colors;
    fill(context, area, back);
    let (across, down) = calendar.shape(area, &sizes);
    let count = across * down;
    for at in 0..count {
        let panel = calendar.panel(area, &sizes, at);
        let title = Rect::new(panel.left, panel.top, panel.right, panel.top + sizes.title);
        fill(context, &panel, month_back);
        fill(context, &title, title_back);
        let color = match calendar.hot == Hit::Title(at) {
            true => theme::ACCENT,
            false => title_color,
        };
        text(context, &title_of(calendar, at), &title, CENTERED, color);
        if calendar.view == View::Month {
            draw_days(window, context, &panel, &sizes, at, count);
            continue;
        }
        let chosen = month_of(calendar.start);
        for cell in 0..12 {
            let place = group_place(&panel, &sizes, cell);
            let (month, is_other) = group_month(calendar.view, calendar.first_of(at), cell);
            let unit = match calendar.view {
                View::Century => 120,
                View::Decade => 12,
                _ => 1,
            };
            if (month..month + unit).contains(&chosen) {
                fill(context, &place, theme::PRESSED);
            } else if calendar.hot == Hit::Group(month) {
                fill(context, &place, theme::HOT);
            }
            let mut inside = place;
            let mut options = CENTERED;
            if calendar.view == View::Century {
                // Son dos líneas, y solo una se centra sola.
                let used = 2 * (sizes.cell.y - 4);
                inside.top += (place.height() - used).max(0) / 2;
                options = format::CENTER | format::NO_PREFIX;
            }
            let color = if is_other { faint } else { plain };
            text(
                context,
                &group_name(calendar.view, month),
                &inside,
                options,
                color,
            );
        }
    }
    let arrows = arrow_places(calendar, area, &sizes);
    for (place, direction, own) in [
        (arrows[0], Direction::Left, Hit::Previous),
        (arrows[1], Direction::Right, Hit::Next),
    ] {
        let color = match calendar.hot == own {
            true => theme::ACCENT,
            false => theme::ARROW,
        };
        chevron(context, &place, direction, 4, color);
    }
    if sizes.today > 0 {
        let place = today_place(calendar, area, &sizes);
        let color = match calendar.hot == Hit::Today {
            true => theme::ACCENT,
            false => plain,
        };
        text(context, &calendar.today_text(), &place, CENTERED, color);
    }
}

/// Contesta qué hay en un punto, y con su sitio si el programa lo espera.
fn describe(window: u64, info: &mut HitInfo) -> u32 {
    const TITLE: u32 = 0x1_0000;
    const TITLE_MONTH: u32 = 0x1_0001;
    const NEXT: u32 = 0x0101_0003;
    const PREVIOUS: u32 = 0x0201_0003;
    const BACK: u32 = 0x2_0000;
    const DATE: u32 = 0x2_0001;
    const DATE_NEXT: u32 = 0x0102_0001;
    const DATE_PREVIOUS: u32 = 0x0202_0001;
    const WEEKDAY: u32 = 0x2_0002;
    const WEEK: u32 = 0x2_0003;
    const TODAY: u32 = 0x3_0000;
    const OLD_SIZE: usize = core::mem::offset_of!(HitInfo, area);
    let found = hit(window, info.at.x, info.at.y);
    let Some(calendar) = state::<Calendar>(window) else {
        return 0;
    };
    let (area, sizes) = (client(window), calendar.sizes(style_of(window)));
    let (mut place, mut at, mut row, mut column) = (Rect::default(), 0, -1, -1);
    info.hit = match found {
        Hit::Nowhere => 0,
        Hit::Back => BACK,
        Hit::Previous => PREVIOUS,
        Hit::Next => NEXT,
        Hit::Title(panel) => {
            at = panel;
            place = calendar.panel(&area, &sizes, panel);
            place.bottom = place.top + sizes.title;
            let width = measuring(calendar.font, |context| {
                measure(context, &title_of(calendar, panel)).x
            });
            let middle = (place.left + place.right) / 2;
            match (info.at.x - middle).abs() * 2 <= width {
                true => TITLE_MONTH,
                false => TITLE,
            }
        }
        Hit::Day(day, panel) => {
            at = panel;
            let month = calendar.first_of(panel);
            let offset = day - calendar.grid_start(month);
            (row, column) = (offset / 7, offset % 7);
            let whole = calendar.panel(&area, &sizes, panel);
            place = day_place(&whole, &sizes, row, column);
            info.time = from_day(day);
            match month_of(day) - month {
                0 => DATE,
                ..0 => DATE_PREVIOUS,
                _ => DATE_NEXT,
            }
        }
        Hit::Group(month) => {
            info.time = from_day(month_start(month));
            DATE
        }
        Hit::Weekday(day) => {
            column = (day - calendar.first_weekday).rem_euclid(7);
            info.time[2] = ((day + 1) % 7) as u16;
            WEEKDAY
        }
        Hit::Week(day) => {
            info.time = from_day(day);
            WEEK
        }
        Hit::Today => {
            place = today_place(calendar, &area, &sizes);
            TODAY
        }
    };
    if info.size as usize > OLD_SIZE {
        (info.area, info.offset, info.row, info.column) = (place, at, row, column);
    }
    info.hit
}

/// `MCM_GETCALENDARGRIDINFO`: dónde está una parte, qué fechas tiene y cómo se llama.
unsafe fn describe_grid(window: u64, grid: &mut Grid) -> bool {
    const WHOLE: u32 = 0;
    const NEXT: u32 = 1;
    const PREVIOUS: u32 = 2;
    const FOOTER: u32 = 3;
    const PANEL: u32 = 4;
    const HEADER: u32 = 5;
    const BODY: u32 = 6;
    const ROW: u32 = 7;
    const CELL: u32 = 8;
    const WANTS_DATE: u32 = 1;
    const WANTS_AREA: u32 = 2;
    const WANTS_NAME: u32 = 4;
    let count = count_panels(window);
    let Some(calendar) = state::<Calendar>(window) else {
        return false;
    };
    let (area, sizes) = (client(window), calendar.sizes(style_of(window)));
    let is_days = calendar.view == View::Month;
    let (rows, columns) = if is_days { (WEEKS, 7) } else { (3, 4) };
    let has_panel = grid.part >= PANEL;
    if grid.part > CELL
        || has_panel && !(0..count).contains(&grid.calendar)
        || grid.part >= ROW && !(-1..rows).contains(&grid.row)
        || grid.part == CELL && !(0..columns).contains(&grid.column)
    {
        return false;
    }
    let first = calendar.first_of(grid.calendar);
    let panel = calendar.panel(&area, &sizes, grid.calendar.max(0));
    let arrows = arrow_places(calendar, &area, &sizes);
    let cell_place = |row: i32, column: i32| match is_days {
        true => day_place(&panel, &sizes, row, column),
        false => group_place(&panel, &sizes, row * 4 + column),
    };
    let day_at = |row: i32, column: i32| match is_days {
        true => calendar.grid_start(first) + row * 7 + column,
        false => month_start(group_month(calendar.view, first, row * 4 + column).0),
    };
    // Hasta cuándo dura una casilla.
    let last_at = |row: i32, column: i32| match calendar.view {
        View::Month => day_at(row, column),
        View::Year => month_start(month_of(day_at(row, column)) + 1) - 1,
        view => month_start(month_of(day_at(row, column)) + view.months() / 10) - 1,
    };
    let panel_dates = (
        month_start(first),
        month_start(first + calendar.view.months()) - 1,
    );
    let (place, (start, end)) = match grid.part {
        WHOLE => (
            area,
            (
                month_start(calendar.first_of(0)),
                month_start(calendar.first_of(count)) - 1,
            ),
        ),
        NEXT => (arrows[1], (0, 0)),
        PREVIOUS => (arrows[0], (0, 0)),
        FOOTER => (
            today_place(calendar, &area, &sizes),
            (calendar.today(), calendar.today()),
        ),
        PANEL => (panel, panel_dates),
        HEADER => {
            let bottom = panel.top + sizes.title;
            (Rect { bottom, ..panel }, panel_dates)
        }
        BODY => {
            let top = panel.top + sizes.title;
            (Rect { top, ..panel }, panel_dates)
        }
        ROW => {
            let (from, to) = (cell_place(grid.row, 0), cell_place(grid.row, columns - 1));
            (
                Rect::new(from.left, from.top, to.right, to.bottom),
                (day_at(grid.row, 0), last_at(grid.row, columns - 1)),
            )
        }
        _ => (
            cell_place(grid.row, grid.column),
            (
                day_at(grid.row, grid.column),
                last_at(grid.row, grid.column),
            ),
        ),
    };
    if grid.flags & WANTS_AREA != 0 {
        grid.area = place;
    }
    if grid.flags & WANTS_DATE != 0 {
        if matches!(grid.part, NEXT | PREVIOUS) || grid.row == -1 && grid.part >= ROW {
            return false;
        }
        (grid.start, grid.end) = (from_day(start), from_day(end));
        grid.selected = (start <= calendar.start && calendar.start <= end) as i32;
    }
    if grid.flags & WANTS_NAME != 0 && !grid.name.is_null() {
        let name = match grid.part {
            HEADER | PANEL => title_of(calendar, grid.calendar),
            FOOTER => calendar.today_text(),
            CELL if is_days && grid.row == -1 => {
                weekday_name((calendar.first_weekday + grid.column) % 7, style_of(window))
            }
            CELL if is_days => wide_text(&alloc::format!("{}", date_of(start).2)),
            CELL => group_name(calendar.view, month_of(start)),
            _ => Vec::new(),
        };
        // SAFETY: cabe lo que se dice.
        unsafe {
            crate::base::give_text(&name, grid.name as u64, grid.name_size as i32, false);
        }
    }
    true
}

/// Lo que ocupan unos cuantos meses enteros, con el borde y la línea de hoy.
fn minimum(calendar: &Calendar, style: u32, (across, down): (i32, i32)) -> Rect {
    let sizes = calendar.sizes(style);
    Rect::sized(
        0,
        0,
        across * sizes.panel.x,
        down * sizes.panel.y + sizes.today,
    )
}

/// Con el marco que le pone el estilo a la ventana.
fn with_border(style: u32, area: Rect) -> Rect {
    let edge = if style & ws::BORDER != 0 { 2 } else { 0 };
    Rect::sized(0, 0, area.width() + edge, area.height() + edge)
}

unsafe fn read_time(address: u64) -> Option<SystemTime> {
    // SAFETY: lo garantiza quien llama.
    unsafe { (address as *const SystemTime).as_ref() }.copied()
}

/// Un día de los que admite el control.
fn valid_day(time: &SystemTime) -> Option<i32> {
    let is_date = dates::is_valid(&[time[0], time[1], 0, time[3], 0, 0, 0, 0]);
    let day = is_date.then(|| day_in(time));
    day.filter(|day| (FIRST_DAY..=LAST_DAY).contains(day))
}

/// Los límites que da un programa, según cuáles diga que valen.
pub unsafe fn read_range(which: u32, address: u64) -> Option<[Option<SystemTime>; 2]> {
    // SAFETY: son dos fechas.
    let given = unsafe { *(address as *const [SystemTime; 2]) };
    let mut limits = [None; 2];
    for (at, flag) in [LIMITED_BELOW, LIMITED_ABOVE].into_iter().enumerate() {
        if which & flag != 0 {
            valid_day(&given[at])?;
            limits[at] = Some(given[at]);
        }
    }
    Some(limits)
}

impl Control for Calendar {
    fn new(_: u64, creation: &Creation) -> Self {
        let today = day_in(&dates::now());
        Self {
            target: creation.parent,
            font: 0,
            bold: 0,
            first_weekday: dates::digit(locale::FIRST_DAY).clamp(0, 6),
            is_own_first: false,
            today: None,
            lowest: None,
            highest: None,
            start: today,
            end: today,
            anchor: today,
            most: 7,
            month: month_of(today),
            view: View::Month,
            delta: 0,
            colors: COLORS,
            states: Vec::new(),
            id: 0,
            border: 4,
            hot: Hit::Nowhere,
            pressed: None,
            is_dragging: false,
        }
    }

    fn message(window: u64, message: u32, w: u64, l: u64) -> u64 {
        let Some(calendar) = state::<Self>(window) else {
            return 0;
        };
        let style = style_of(window);
        let is_multiple = style & style::MULTIPLE != 0;
        match message {
            wm::CREATE => {
                set_bold(window, 0);
                ask_states(window);
                0
            }
            wm::DESTROY => {
                // SAFETY: la letra es de aquí.
                unsafe { DeleteObject(core::mem::take(&mut calendar.bold)) };
                0
            }
            mcm::GET_CURRENT => {
                let target = l as *mut SystemTime;
                if is_multiple || target.is_null() {
                    return 0;
                }
                // SAFETY: es una fecha.
                unsafe { *target = from_day(calendar.start) };
                1
            }
            mcm::SET_CURRENT => {
                // SAFETY: es una fecha, o nada.
                let day = unsafe { read_time(l) }.and_then(|time| valid_day(&time));
                match day {
                    Some(day) if !is_multiple && calendar.range().contains(&day) => {
                        calendar.anchor = day;
                        select(window, day, day);
                        reveal(window, day);
                        1
                    }
                    _ => 0,
                }
            }
            mcm::GET_MOST if !is_multiple => 1,
            mcm::GET_MOST => calendar.most as u64,
            mcm::SET_MOST => {
                if !is_multiple || (w as i32) < 1 {
                    return 0;
                }
                calendar.most = w as i32;
                1
            }
            mcm::GET_SELECTION => {
                let target = l as *mut [SystemTime; 2];
                if !is_multiple || target.is_null() {
                    return 0;
                }
                // SAFETY: son dos fechas.
                unsafe { *target = [from_day(calendar.start), from_day(calendar.end)] };
                1
            }
            mcm::SET_SELECTION => {
                if !is_multiple || l == 0 {
                    return 0;
                }
                // SAFETY: son dos fechas.
                let days = unsafe { *(l as *const [SystemTime; 2]) }.map(|time| valid_day(&time));
                let [Some(one), Some(other)] = days else {
                    return 0;
                };
                let (start, end) = (one.min(other), one.max(other));
                let range = calendar.range();
                if !range.contains(&start) || !range.contains(&end) || end - start >= calendar.most
                {
                    return 0;
                }
                calendar.anchor = start;
                select(window, start, end);
                reveal(window, end);
                1
            }
            mcm::GET_MONTHS => {
                /// También los que asoman.
                const PARTIAL: u64 = 1;
                let extra = (w == PARTIAL) as i32;
                let count = count_panels(window);
                let (first, last) = (calendar.month - extra, calendar.month + count + extra);
                // SAFETY: son dos fechas, o nada.
                if let Some(target) = unsafe { (l as *mut [SystemTime; 2]).as_mut() } {
                    *target = [
                        from_day(month_start(first)),
                        from_day(month_start(last) - 1),
                    ];
                }
                (count + 2 * extra) as u64
            }
            mcm::SET_STATES => {
                if style & style::DAY_STATES == 0 || w as i32 != count_panels(window) + 2 {
                    return 0;
                }
                // SAFETY: son tantos como se dice.
                let months = unsafe { core::slice::from_raw_parts(l as *const u32, w as usize) };
                calendar.states = months.to_vec();
                redraw(window);
                1
            }
            mcm::GET_MINIMUM => {
                // SAFETY: es un rectángulo, o nada.
                let Some(target) = (unsafe { (l as *mut Rect).as_mut() }) else {
                    return 0;
                };
                *target = with_border(style, minimum(calendar, style, (1, 1)));
                1
            }
            mcm::SIZE_TO_MINIMUM => {
                // SAFETY: es un rectángulo, o nada.
                let Some(target) = (unsafe { (l as *mut Rect).as_mut() }) else {
                    return 0;
                };
                let shape = calendar.shape(target, &calendar.sizes(style));
                let size = with_border(style, minimum(calendar, style, shape));
                *target = Rect::sized(target.left, target.top, size.width(), size.height());
                0
            }
            mcm::GET_TODAY_WIDTH => {
                let text = calendar.today_text();
                measuring(calendar.font, |context| measure(context, &text).x) as u64
            }
            mcm::SET_COLOR | mcm::GET_COLOR => {
                let Some(color) = calendar.colors.get_mut(w as usize) else {
                    return -1i64 as u64;
                };
                let old = *color;
                if message == mcm::SET_COLOR {
                    *color = l as u32;
                    redraw(window);
                }
                old as u64
            }
            mcm::SET_TODAY => {
                // SAFETY: es una fecha, o nada para volver a la del equipo.
                calendar.today = unsafe { read_time(l) }.and_then(|time| valid_day(&time));
                redraw(window);
                0
            }
            mcm::GET_TODAY => {
                // SAFETY: es una fecha, o nada.
                let Some(target) = (unsafe { (l as *mut SystemTime).as_mut() }) else {
                    return 0;
                };
                *target = from_day(calendar.today());
                1
            }
            mcm::HIT_TEST => {
                // SAFETY: es una `MCHITTESTINFO`, o nada.
                match unsafe { (l as *mut HitInfo).as_mut() } {
                    Some(info) => describe(window, info) as u64,
                    None => 0,
                }
            }
            mcm::SET_FIRST_WEEKDAY => {
                let old = pack(calendar.first_weekday, calendar.is_own_first as i32);
                let usual = dates::digit(locale::FIRST_DAY).clamp(0, 6);
                (calendar.first_weekday, calendar.is_own_first) = match l as i32 {
                    day @ 0..7 => (day, day != usual),
                    _ => (usual, false),
                };
                redraw(window);
                old
            }
            mcm::GET_FIRST_WEEKDAY => pack(calendar.first_weekday, calendar.is_own_first as i32),
            mcm::GET_RANGE => {
                let limits = [calendar.lowest, calendar.highest];
                // SAFETY: son dos fechas, o nada.
                if let Some(target) = unsafe { (l as *mut [SystemTime; 2]).as_mut() } {
                    *target = limits.map(|day| day.map_or([0; 8], from_day));
                }
                let below = limits[0].map_or(0, |_| LIMITED_BELOW);
                (below | limits[1].map_or(0, |_| LIMITED_ABOVE)) as u64
            }
            mcm::SET_RANGE => {
                // SAFETY: son dos fechas.
                let Some(limits) = (unsafe { read_range(w as u32, l) }) else {
                    return 0;
                };
                let [mut lowest, mut highest] = limits.map(|time| time.map(|time| day_in(&time)));
                if let (Some(low), Some(high)) = (lowest, highest)
                    && low > high
                {
                    (lowest, highest) = (highest, lowest);
                }
                (calendar.lowest, calendar.highest) = (lowest, highest);
                let (start, end) = (
                    calendar.clamped(calendar.start),
                    calendar.clamped(calendar.end),
                );
                calendar.anchor = start;
                select(window, start, end);
                reveal(window, start);
                redraw(window);
                1
            }
            mcm::GET_DELTA => match calendar.delta {
                0 => count_panels(window) as u64,
                delta => delta as u64,
            },
            mcm::SET_DELTA => core::mem::replace(&mut calendar.delta, (w as i32).max(0)) as u64,
            mcm::GET_VIEW => calendar.view as u64,
            mcm::SET_VIEW => match View::from(l as u32) {
                Some(view) => {
                    change_view(window, view);
                    1
                }
                None => 0,
            },
            mcm::GET_COUNT => count_panels(window) as u64,
            mcm::GET_GRID => {
                // SAFETY: es una `MCGRIDINFO`, o nada.
                match unsafe { (l as *mut Grid).as_mut() } {
                    // SAFETY: el nombre cabe donde dice quien llama.
                    Some(grid) => unsafe { describe_grid(window, grid) as u64 },
                    None => 0,
                }
            }
            mcm::GET_ID => calendar.id as u64,
            // Solo se usa el gregoriano, pero se recuerda cuál ha pedido.
            mcm::SET_ID => {
                calendar.id = w as u32;
                0
            }
            mcm::SET_BORDER => {
                calendar.border = if w != 0 { (l as i32).max(0) } else { 4 };
                redraw(window);
                0
            }
            mcm::GET_BORDER => calendar.border as u64,
            wm::LEFT_DOWN | wm::LEFT_DOUBLE => {
                if style & ws::CHILD != 0 {
                    // SAFETY: no lleva punteros.
                    unsafe { SetFocus(window) };
                }
                let at = hit(window, low(l), high(l));
                press(window, at, is_pressed(key::SHIFT));
                0
            }
            wm::MOUSE_MOVE => {
                let at = hit(window, low(l), high(l));
                if calendar.is_dragging {
                    if let Hit::Day(day, _) = at {
                        pick(window, day, true);
                    }
                    return 0;
                }
                if calendar.hot != at {
                    calendar.hot = at;
                    crate::base::watch_leave(window);
                    redraw(window);
                }
                0
            }
            wm::MOUSE_LEAVE => {
                calendar.hot = Hit::Nowhere;
                redraw(window);
                0
            }
            wm::LEFT_UP | wm::CAPTURE_CHANGED => {
                let was_dragging = core::mem::take(&mut calendar.is_dragging);
                let was_pressed = calendar.pressed.take().is_some();
                if was_pressed {
                    // SAFETY: no lleva punteros.
                    unsafe { KillTimer(window, REPEAT) };
                }
                if message == wm::LEFT_UP && (was_dragging || was_pressed) {
                    // SAFETY: no lleva punteros.
                    unsafe { ReleaseCapture() };
                    if was_dragging {
                        tell_selection(window, mcn::SELECT);
                    }
                }
                0
            }
            wm::TIMER => {
                const NEXT_MS: u32 = 200;
                if let Some(forward) = calendar.pressed {
                    // SAFETY: no lleva punteros.
                    unsafe { SetTimer(window, REPEAT, NEXT_MS, 0) };
                    turn(window, forward);
                }
                0
            }
            wm::WHEEL => {
                turn(window, high(w) < 0);
                0
            }
            wm::KEY_DOWN => {
                press_key(window, w);
                0
            }
            wm::SET_FOCUS | wm::KILL_FOCUS => {
                let code = match message {
                    wm::SET_FOCUS => crate::base::nm::FOCUS,
                    _ => crate::base::nm::NO_FOCUS,
                };
                tell(window, code, &mut Header::default());
                redraw(window);
                0
            }
            wm::SET_FONT => {
                calendar.font = w;
                set_bold(window, w);
                redraw(window);
                0
            }
            wm::GET_FONT => calendar.font,
            wm::SIZE => {
                ask_states(window);
                redraw(window);
                0
            }
            wm::ENABLE => {
                redraw(window);
                0
            }
            // Las flechas y las letras.
            wm::GET_DIALOG_CODE => 0x81,
            wm::ERASE_BACKGROUND => 1,
            wm::PAINT | wm::PRINT_CLIENT => {
                let font = calendar.font;
                paint(window, w, font, |context, area, _| {
                    draw(window, context, area)
                });
                0
            }
            _ => shared(window, message, w, l),
        }
    }
}

/// Prepara la negrita de una letra.
fn set_bold(window: u64, font: u64) {
    const BOLD: i32 = 700;
    let mut data = core::mem::MaybeUninit::<LogFont>::uninit();
    let size = size_of::<LogFont>() as i32;
    // SAFETY: cabe la descripción de la letra, y solo se lee si se ha dado entera.
    let bold = unsafe {
        if GetObjectW(font_or_default(font), size, data.as_mut_ptr().cast()) != size {
            return;
        }
        let mut data = data.assume_init();
        data.weight = BOLD;
        CreateFontIndirectW(&data)
    };
    if let Some(calendar) = state::<Calendar>(window) {
        let old = core::mem::replace(&mut calendar.bold, bold);
        // SAFETY: la de antes era de aquí.
        unsafe { DeleteObject(old) };
    }
}

/// A quién avisa un calendario suelto: quien lo abre no es una ventana principal, y la dueña
/// de una ventana suelta siempre lo es.
pub fn set_target(calendar: u64, target: u64) {
    if let Some(calendar) = state::<Calendar>(calendar) {
        calendar.target = target;
    }
}
