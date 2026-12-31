//! What makes a task start, as `TASK_TRIGGER` says it.

use crate::*;
use ordenes::tasks::definition::{Event, Trigger};
use ordenes::tasks::now;
use ordenes::tasks::time::{DAY, Days, day_number, days_in, parts};
use ordenes::tasks::words::trigger_text;
use std::sync::Arc;
use windows::Win32::Foundation::SCHED_E_TASK_NOT_V1_COMPAT;

pub type Shared = Arc<Mutex<Trigger>>;

const MINUTE: i64 = 60;

/// Whether one of these can say it.
pub fn can_be_said(trigger: &Trigger) -> bool {
    match &trigger.event {
        Event::Time | Event::Calendar(_) => trigger.start.is_some(),
        Event::Boot | Event::Logon | Event::Idle => trigger.user.is_empty(),
        _ => false,
    }
}

/// What a new one has: every day from now, but disabled until it is changed.
pub fn new() -> Trigger {
    let mut new = Trigger::new(Event::Calendar(Days::Every(1)));
    new.start = Some(now() / MINUTE * MINUTE);
    new.is_enabled = false;
    new
}

fn write(trigger: &Trigger) -> Result<TASK_TRIGGER> {
    let [year, month, day, hour, minute, _] = parts(trigger.start.unwrap_or_else(now));
    let mut new = TASK_TRIGGER {
        cbTriggerSize: size_of::<TASK_TRIGGER>() as u16,
        wBeginYear: year as u16,
        wBeginMonth: month as u16,
        wBeginDay: day as u16,
        wStartHour: hour as u16,
        wStartMinute: minute as u16,
        MinutesInterval: (trigger.repetition.interval / MINUTE) as u32,
        ..Default::default()
    };
    if trigger.repetition.interval > 0 {
        // Without an end it is the longest one.
        let duration = trigger.repetition.duration;
        let duration = duration.map(|duration| duration / MINUTE);
        new.MinutesDuration = duration.unwrap_or(u32::MAX as i64) as u32;
        if trigger.repetition.stops_at_end {
            new.rgFlags |= TASK_TRIGGER_FLAG_KILL_AT_DURATION_END;
        }
    }
    if let Some(end) = trigger.end {
        let [year, month, day, ..] = parts(end);
        (new.wEndYear, new.wEndMonth, new.wEndDay) = (year as u16, month as u16, day as u16);
        new.rgFlags |= TASK_TRIGGER_FLAG_HAS_END_DATE;
    }
    if !trigger.is_enabled {
        new.rgFlags |= TASK_TRIGGER_FLAG_DISABLED;
    }
    let data = &mut new.Type;
    new.TriggerType = match &trigger.event {
        Event::Time => TASK_TIME_TRIGGER_ONCE,
        Event::Boot => TASK_EVENT_TRIGGER_AT_SYSTEMSTART,
        Event::Logon => TASK_EVENT_TRIGGER_AT_LOGON,
        Event::Idle => TASK_EVENT_TRIGGER_ON_IDLE,
        Event::Calendar(Days::Every(count)) => {
            data.Daily.DaysInterval = *count as u16;
            TASK_TIME_TRIGGER_DAILY
        }
        Event::Calendar(Days::Weeks { interval, days }) => {
            data.Weekly = WEEKLY {
                WeeksInterval: *interval as u16,
                rgfDaysOfTheWeek: *days as u16,
            };
            TASK_TIME_TRIGGER_WEEKLY
        }
        Event::Calendar(Days::Month { months, days }) => {
            data.MonthlyDate = MONTHLYDATE {
                rgfDays: *days,
                rgfMonths: *months as u16,
            };
            TASK_TIME_TRIGGER_MONTHLYDATE
        }
        Event::Calendar(Days::MonthWeek {
            months,
            weeks,
            days,
        }) => {
            data.MonthlyDOW = MONTHLYDOW {
                // There it is a number.
                wWhichWeek: weeks.trailing_zeros() as u16 + 1,
                rgfDaysOfTheWeek: *days as u16,
                rgfMonths: *months as u16,
            };
            TASK_TIME_TRIGGER_MONTHLYDOW
        }
        _ => return fail(SCHED_E_TASK_NOT_V1_COMPAT),
    };
    Ok(new)
}

fn date(year: u16, month: u16, day: u16) -> Result<i64> {
    let [year, month, day] = [year, month, day].map(i64::from);
    let is_one = (1601..=30827).contains(&year)
        && (1..=12).contains(&month)
        && (1..=days_in(year, month)).contains(&day);
    match is_one {
        true => Ok(day_number(year, month, day) * DAY),
        false => fail(E_INVALIDARG),
    }
}

fn read(new: &TASK_TRIGGER) -> Result<Trigger> {
    const ALL_DAYS: u32 = 0x7FFF_FFFF;
    const ALL_MONTHS: u32 = 0xFFF;
    const WHOLE_WEEK: u32 = 0x7F;
    let within = |mask: u32, all: u32| match mask {
        0 => fail(E_INVALIDARG),
        mask if mask & !all != 0 => fail(E_INVALIDARG),
        mask => Ok(mask),
    };
    let count = |count: u16| match count {
        0 => fail(E_INVALIDARG),
        count => Ok(count as i64),
    };
    let is_bad = new.cbTriggerSize as usize != size_of::<TASK_TRIGGER>()
        || new.wStartHour > 23
        || new.wStartMinute > 59
        || new.MinutesInterval > 0 && new.MinutesDuration <= new.MinutesInterval;
    if is_bad {
        return fail(E_INVALIDARG);
    }
    let data = &new.Type;
    // SAFETY: they are only numbers, and the kind says which ones they are.
    let event = unsafe {
        match new.TriggerType {
            TASK_TIME_TRIGGER_ONCE => Event::Time,
            TASK_EVENT_TRIGGER_AT_SYSTEMSTART => Event::Boot,
            TASK_EVENT_TRIGGER_AT_LOGON => Event::Logon,
            TASK_EVENT_TRIGGER_ON_IDLE => Event::Idle,
            TASK_TIME_TRIGGER_DAILY => {
                Event::Calendar(Days::Every(count(data.Daily.DaysInterval)?))
            }
            TASK_TIME_TRIGGER_WEEKLY => Event::Calendar(Days::Weeks {
                interval: count(data.Weekly.WeeksInterval)?,
                days: within(data.Weekly.rgfDaysOfTheWeek as u32, WHOLE_WEEK)?,
            }),
            TASK_TIME_TRIGGER_MONTHLYDATE => Event::Calendar(Days::Month {
                months: within(data.MonthlyDate.rgfMonths as u32, ALL_MONTHS)?,
                days: within(data.MonthlyDate.rgfDays, ALL_DAYS)?,
            }),
            TASK_TIME_TRIGGER_MONTHLYDOW => Event::Calendar(Days::MonthWeek {
                months: within(data.MonthlyDOW.rgfMonths as u32, ALL_MONTHS)?,
                weeks: match data.MonthlyDOW.wWhichWeek {
                    week @ 1..=5 => 1 << (week - 1),
                    _ => return fail(E_INVALIDARG),
                },
                days: within(data.MonthlyDOW.rgfDaysOfTheWeek as u32, WHOLE_WEEK)?,
            }),
            _ => return fail(E_INVALIDARG),
        }
    };
    let start = date(new.wBeginYear, new.wBeginMonth, new.wBeginDay)?;
    let mut trigger = Trigger::new(event);
    let time = new.wStartHour as i64 * 60 + new.wStartMinute as i64;
    trigger.start = Some(start + time * MINUTE);
    if new.rgFlags & TASK_TRIGGER_FLAG_HAS_END_DATE != 0 {
        let end = date(new.wEndYear, new.wEndMonth, new.wEndDay)?;
        trigger.end = Some(end + DAY - 1);
    }
    if new.MinutesInterval > 0 {
        trigger.repetition.interval = new.MinutesInterval as i64 * MINUTE;
        let duration = Some(new.MinutesDuration).filter(|one| *one != u32::MAX);
        trigger.repetition.duration = duration.map(|one| one as i64 * MINUTE);
        let stops = new.rgFlags & TASK_TRIGGER_FLAG_KILL_AT_DURATION_END != 0;
        trigger.repetition.stops_at_end = stops;
    }
    trigger.is_enabled = new.rgFlags & TASK_TRIGGER_FLAG_DISABLED == 0;
    Ok(trigger)
}

#[implement(ITaskTrigger)]
pub struct Object(pub Shared);

impl ITaskTrigger_Impl for Object_Impl {
    fn SetTrigger(&self, new: *const TASK_TRIGGER) -> Result<()> {
        // SAFETY: the caller guarantees it, if it is there.
        let new = unsafe { new.as_ref() }.ok_or(Error::from_hresult(E_INVALIDARG))?;
        let new = read(new)?;
        let mut own = lock(&self.0);
        let id = std::mem::take(&mut own.id);
        *own = Trigger { id, ..new };
        Ok(())
    }
    fn GetTrigger(&self, target: *mut TASK_TRIGGER) -> Result<()> {
        put(target, write(&lock(&self.0))?)
    }
    fn GetTriggerString(&self) -> Result<PWSTR> {
        give_text(&trigger_text(&lock(&self.0)))
    }
}
