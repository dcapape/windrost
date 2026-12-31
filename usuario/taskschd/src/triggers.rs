//! What makes a task start, and the list of them.

use crate::common::*;
use crate::definition::State;
use crate::lists;
use ordenes::tasks::definition::{CHANGES, Change, Event, Trigger};
use ordenes::tasks::offset;
use ordenes::tasks::time::Days;

pub type Shared = Arc<Mutex<Trigger>>;

fn kind_of(event: &Event) -> TASK_TRIGGER_TYPE2 {
    match event {
        Event::Time => TASK_TRIGGER_TIME,
        Event::Calendar(Days::Every(_)) => TASK_TRIGGER_DAILY,
        Event::Calendar(Days::Weeks { .. }) => TASK_TRIGGER_WEEKLY,
        Event::Calendar(Days::Month { .. }) => TASK_TRIGGER_MONTHLY,
        Event::Calendar(Days::MonthWeek { .. }) => TASK_TRIGGER_MONTHLYDOW,
        Event::Boot => TASK_TRIGGER_BOOT,
        Event::Logon => TASK_TRIGGER_LOGON,
        Event::Idle => TASK_TRIGGER_IDLE,
        Event::Registration => TASK_TRIGGER_REGISTRATION,
        Event::Log { .. } => TASK_TRIGGER_EVENT,
        Event::Session(_) => TASK_TRIGGER_SESSION_STATE_CHANGE,
    }
}

fn new_event(kind: TASK_TRIGGER_TYPE2) -> Result<Event> {
    const ALL_MONTHS: u32 = 0xFFF;
    Ok(match kind {
        TASK_TRIGGER_TIME => Event::Time,
        TASK_TRIGGER_DAILY => Event::Calendar(Days::Every(1)),
        TASK_TRIGGER_WEEKLY => Event::Calendar(Days::Weeks {
            interval: 1,
            days: 1,
        }),
        TASK_TRIGGER_MONTHLY => Event::Calendar(Days::Month {
            months: ALL_MONTHS,
            days: 1,
        }),
        TASK_TRIGGER_MONTHLYDOW => Event::Calendar(Days::MonthWeek {
            months: ALL_MONTHS,
            weeks: 1,
            days: 1,
        }),
        TASK_TRIGGER_BOOT => Event::Boot,
        TASK_TRIGGER_LOGON => Event::Logon,
        TASK_TRIGGER_IDLE => Event::Idle,
        TASK_TRIGGER_REGISTRATION => Event::Registration,
        TASK_TRIGGER_EVENT => Event::Log {
            query: String::new(),
            values: Vec::new(),
        },
        TASK_TRIGGER_SESSION_STATE_CHANGE => Event::Session(Change::Connect),
        _ => return fail(E_INVALIDARG),
    })
}

fn object(trigger: Shared) -> Result<ITrigger> {
    let kind = kind_of(&lock(&trigger).event);
    match kind {
        TASK_TRIGGER_TIME => ITimeTrigger::from(Time(trigger)).cast(),
        TASK_TRIGGER_DAILY => IDailyTrigger::from(Daily(trigger)).cast(),
        TASK_TRIGGER_WEEKLY => IWeeklyTrigger::from(Weekly(trigger)).cast(),
        TASK_TRIGGER_MONTHLY => IMonthlyTrigger::from(Monthly(trigger)).cast(),
        TASK_TRIGGER_MONTHLYDOW => IMonthlyDOWTrigger::from(MonthlyWeek(trigger)).cast(),
        TASK_TRIGGER_BOOT => IBootTrigger::from(Boot(trigger)).cast(),
        TASK_TRIGGER_LOGON => ILogonTrigger::from(Logon(trigger)).cast(),
        TASK_TRIGGER_IDLE => IIdleTrigger::from(Idle(trigger)).cast(),
        TASK_TRIGGER_EVENT => IEventTrigger::from(Log(trigger)).cast(),
        TASK_TRIGGER_SESSION_STATE_CHANGE => {
            ISessionStateChangeTrigger::from(Session(trigger)).cast()
        }
        _ => IRegistrationTrigger::from(Registration(trigger)).cast(),
    }
}

fn read_date(text: &BSTR) -> Result<Option<i64>> {
    read_with(text, |text| parse_date(text, offset()))
}

/// What a trigger says or takes from the days when it fires.
macro_rules! days {
    ($own:expr, $kind:ident, $field:ident) => {
        match &mut lock(&$own.0).event {
            Event::Calendar(Days::$kind { $field, .. }) => $field.to_owned(),
            _ => return fail(E_INVALIDARG),
        }
    };
    ($own:expr, $kind:ident, $field:ident = $value:expr) => {
        match &mut lock(&$own.0).event {
            Event::Calendar(Days::$kind { $field, .. }) => {
                *$field = $value;
                Ok(())
            }
            _ => fail(E_INVALIDARG),
        }
    };
}

#[implement(ITimeTrigger)]
struct Time(Shared);
#[implement(IBootTrigger)]
struct Boot(Shared);
#[implement(IRegistrationTrigger)]
struct Registration(Shared);
#[implement(IIdleTrigger)]
struct Idle(Shared);
#[implement(ILogonTrigger)]
struct Logon(Shared);
#[implement(IEventTrigger)]
struct Log(Shared);
#[implement(ISessionStateChangeTrigger)]
struct Session(Shared);
#[implement(IDailyTrigger)]
struct Daily(Shared);
#[implement(IWeeklyTrigger)]
struct Weekly(Shared);
#[implement(IMonthlyTrigger)]
struct Monthly(Shared);
#[implement(IMonthlyDOWTrigger)]
struct MonthlyWeek(Shared);

/// What all the kinds have, and what is only of each one.
macro_rules! triggers {
    ($($own:ident $interface_trait:ident { $($rest:tt)* })*) => {$(
        impl ITrigger_Impl for $own {
            fn Type(&self, target: *mut TASK_TRIGGER_TYPE2) -> Result<()> {
                put(target, kind_of(&lock(&self.0).event))
            }
            fn Id(&self, target: *mut BSTR) -> Result<()> {
                put_text(target, &lock(&self.0).id)
            }
            fn SetId(&self, id: &BSTR) -> Result<()> {
                lock(&self.0).id = id.to_string();
                Ok(())
            }
            fn Repetition(&self) -> Result<IRepetitionPattern> {
                Ok(Pattern(self.0.clone()).into())
            }
            fn SetRepetition(&self, pattern: Ref<IRepetitionPattern>) -> Result<()> {
                let pattern = pattern.ok()?.cast_object_ref::<Pattern>()?;
                let copy = lock(&pattern.0).repetition.clone();
                lock(&self.0).repetition = copy;
                Ok(())
            }
            fn ExecutionTimeLimit(&self, target: *mut BSTR) -> Result<()> {
                let limit = lock(&self.0).limit;
                put_text(target, &limit.map_or(String::new(), write_span))
            }
            fn SetExecutionTimeLimit(&self, limit: &BSTR) -> Result<()> {
                lock(&self.0).limit = read_span(limit)?;
                Ok(())
            }
            fn StartBoundary(&self, target: *mut BSTR) -> Result<()> {
                let start = lock(&self.0).start;
                put_text(target, &start.map_or(String::new(), write_date))
            }
            fn SetStartBoundary(&self, start: &BSTR) -> Result<()> {
                lock(&self.0).start = read_date(start)?;
                Ok(())
            }
            fn EndBoundary(&self, target: *mut BSTR) -> Result<()> {
                let end = lock(&self.0).end;
                put_text(target, &end.map_or(String::new(), write_date))
            }
            fn SetEndBoundary(&self, end: &BSTR) -> Result<()> {
                lock(&self.0).end = read_date(end)?;
                Ok(())
            }
            fn Enabled(&self, target: *mut VARIANT_BOOL) -> Result<()> {
                put_flag(target, lock(&self.0).is_enabled)
            }
            fn SetEnabled(&self, is_enabled: VARIANT_BOOL) -> Result<()> {
                lock(&self.0).is_enabled = is_enabled.as_bool();
                Ok(())
            }
        }

        impl $interface_trait for $own { $($rest)* }
    )*};
}

/// The delay, which is at random in those that have a time.
macro_rules! delay {
    ($get:ident, $set:ident) => {
        fn $get(&self, target: *mut BSTR) -> Result<()> {
            let delay = Some(lock(&self.0).delay).filter(|delay| *delay > 0);
            put_text(target, &delay.map_or(String::new(), write_span))
        }
        fn $set(&self, delay: &BSTR) -> Result<()> {
            lock(&self.0).delay = read_span(delay)?.unwrap_or(0);
            Ok(())
        }
    };
}

/// The bit of the last day or the last week, which COM has apart.
fn with_bit(mask: u32, bit: u32, is_set: bool) -> u32 {
    mask & !(1 << bit) | (is_set as u32) << bit
}

const LAST_DAY: u32 = 31;
const LAST_WEEK: u32 = 4;

triggers! {
    Time_Impl ITimeTrigger_Impl {
        delay!(RandomDelay, SetRandomDelay);
    }
    Boot_Impl IBootTrigger_Impl {
        delay!(Delay, SetDelay);
    }
    Registration_Impl IRegistrationTrigger_Impl {
        delay!(Delay, SetDelay);
    }
    Idle_Impl IIdleTrigger_Impl {}
    Logon_Impl ILogonTrigger_Impl {
        delay!(Delay, SetDelay);
        fn UserId(&self, target: *mut BSTR) -> Result<()> {
            put_text(target, &lock(&self.0).user)
        }
        fn SetUserId(&self, user: &BSTR) -> Result<()> {
            lock(&self.0).user = user.to_string();
            Ok(())
        }
    }
    Log_Impl IEventTrigger_Impl {
        delay!(Delay, SetDelay);
        fn Subscription(&self, target: *mut BSTR) -> Result<()> {
            match &lock(&self.0).event {
                Event::Log { query, .. } => put_text(target, query),
                _ => fail(E_INVALIDARG),
            }
        }
        fn SetSubscription(&self, text: &BSTR) -> Result<()> {
            match &mut lock(&self.0).event {
                Event::Log { query, .. } => *query = text.to_string(),
                _ => return fail(E_INVALIDARG),
            }
            Ok(())
        }
        fn ValueQueries(&self) -> Result<ITaskNamedValueCollection> {
            Ok(Values(self.0.clone()).into())
        }
        fn SetValueQueries(&self, new: Ref<ITaskNamedValueCollection>) -> Result<()> {
            let new = new.ok()?.cast_object_ref::<Values>()?;
            let copy = with_values(&new.0, |values| values.clone())?;
            with_values(&self.0, |values| *values = copy)
        }
    }
    Session_Impl ISessionStateChangeTrigger_Impl {
        delay!(Delay, SetDelay);
        fn UserId(&self, target: *mut BSTR) -> Result<()> {
            put_text(target, &lock(&self.0).user)
        }
        fn SetUserId(&self, user: &BSTR) -> Result<()> {
            lock(&self.0).user = user.to_string();
            Ok(())
        }
        fn StateChange(&self, target: *mut TASK_SESSION_STATE_CHANGE_TYPE) -> Result<()> {
            match lock(&self.0).event {
                Event::Session(change) => put(target, TASK_SESSION_STATE_CHANGE_TYPE(change as i32)),
                _ => fail(E_INVALIDARG),
            }
        }
        fn SetStateChange(&self, kind: TASK_SESSION_STATE_CHANGE_TYPE) -> Result<()> {
            let found = CHANGES.iter().find(|one| one.0 as i32 == kind.0);
            let (change, _) = found.ok_or(Error::from_hresult(E_INVALIDARG))?;
            lock(&self.0).event = Event::Session(*change);
            Ok(())
        }
    }
    Daily_Impl IDailyTrigger_Impl {
        delay!(RandomDelay, SetRandomDelay);
        fn DaysInterval(&self, target: *mut i16) -> Result<()> {
            match lock(&self.0).event {
                Event::Calendar(Days::Every(interval)) => put(target, interval as i16),
                _ => fail(E_INVALIDARG),
            }
        }
        fn SetDaysInterval(&self, interval: i16) -> Result<()> {
            if interval < 1 {
                return fail(E_INVALIDARG);
            }
            lock(&self.0).event = Event::Calendar(Days::Every(interval as i64));
            Ok(())
        }
    }
    Weekly_Impl IWeeklyTrigger_Impl {
        delay!(RandomDelay, SetRandomDelay);
        fn DaysOfWeek(&self, target: *mut i16) -> Result<()> {
            put(target, days!(self, Weeks, days) as i16)
        }
        fn SetDaysOfWeek(&self, mask: i16) -> Result<()> {
            days!(self, Weeks, days = mask as u32 & 0x7F)
        }
        fn WeeksInterval(&self, target: *mut i16) -> Result<()> {
            put(target, days!(self, Weeks, interval) as i16)
        }
        fn SetWeeksInterval(&self, weeks: i16) -> Result<()> {
            if weeks < 1 {
                return fail(E_INVALIDARG);
            }
            days!(self, Weeks, interval = weeks as i64)
        }
    }
    Monthly_Impl IMonthlyTrigger_Impl {
        delay!(RandomDelay, SetRandomDelay);
        fn DaysOfMonth(&self, target: *mut i32) -> Result<()> {
            put(target, with_bit(days!(self, Month, days), LAST_DAY, false) as i32)
        }
        fn SetDaysOfMonth(&self, mask: i32) -> Result<()> {
            let last = days!(self, Month, days) >> LAST_DAY != 0;
            days!(self, Month, days = with_bit(mask as u32, LAST_DAY, last))
        }
        fn MonthsOfYear(&self, target: *mut i16) -> Result<()> {
            put(target, days!(self, Month, months) as i16)
        }
        fn SetMonthsOfYear(&self, mask: i16) -> Result<()> {
            days!(self, Month, months = mask as u32 & 0xFFF)
        }
        fn RunOnLastDayOfMonth(&self, target: *mut VARIANT_BOOL) -> Result<()> {
            put_flag(target, days!(self, Month, days) >> LAST_DAY != 0)
        }
        fn SetRunOnLastDayOfMonth(&self, is_last: VARIANT_BOOL) -> Result<()> {
            let mask = days!(self, Month, days);
            days!(self, Month, days = with_bit(mask, LAST_DAY, is_last.as_bool()))
        }
    }
    MonthlyWeek_Impl IMonthlyDOWTrigger_Impl {
        delay!(RandomDelay, SetRandomDelay);
        fn DaysOfWeek(&self, target: *mut i16) -> Result<()> {
            put(target, days!(self, MonthWeek, days) as i16)
        }
        fn SetDaysOfWeek(&self, mask: i16) -> Result<()> {
            days!(self, MonthWeek, days = mask as u32 & 0x7F)
        }
        fn WeeksOfMonth(&self, target: *mut i16) -> Result<()> {
            put(target, (days!(self, MonthWeek, weeks) & 0xF) as i16)
        }
        fn SetWeeksOfMonth(&self, mask: i16) -> Result<()> {
            let last = days!(self, MonthWeek, weeks) >> LAST_WEEK != 0;
            days!(self, MonthWeek, weeks = with_bit(mask as u32 & 0xF, LAST_WEEK, last))
        }
        fn MonthsOfYear(&self, target: *mut i16) -> Result<()> {
            put(target, days!(self, MonthWeek, months) as i16)
        }
        fn SetMonthsOfYear(&self, mask: i16) -> Result<()> {
            days!(self, MonthWeek, months = mask as u32 & 0xFFF)
        }
        fn RunOnLastWeekOfMonth(&self, target: *mut VARIANT_BOOL) -> Result<()> {
            put_flag(target, days!(self, MonthWeek, weeks) >> LAST_WEEK != 0)
        }
        fn SetRunOnLastWeekOfMonth(&self, is_last: VARIANT_BOOL) -> Result<()> {
            let mask = days!(self, MonthWeek, weeks);
            days!(self, MonthWeek, weeks = with_bit(mask, LAST_WEEK, is_last.as_bool()))
        }
    }
}

/// What is taken from the event for the arguments of the actions.
#[implement(ITaskNamedValueCollection)]
struct Values(Shared);

/// One of them, by its place.
#[implement(ITaskNamedValuePair)]
struct Pair(Shared, usize);

fn with_values<T>(
    trigger: &Shared,
    what: impl FnOnce(&mut Vec<(String, String)>) -> T,
) -> Result<T> {
    match &mut lock(trigger).event {
        Event::Log { values, .. } => Ok(what(values)),
        _ => fail(E_INVALIDARG),
    }
}

impl Pair {
    fn with<T>(&self, what: impl FnOnce(&mut (String, String)) -> T) -> Result<T> {
        with_values(&self.0, |values| values.get_mut(self.1).map(what))?
            .ok_or(Error::from_hresult(E_INVALIDARG))
    }
}

impl ITaskNamedValuePair_Impl for Pair_Impl {
    fn Name(&self, target: *mut BSTR) -> Result<()> {
        put_text(target, &self.with(|one| one.0.clone())?)
    }
    fn SetName(&self, name: &BSTR) -> Result<()> {
        self.with(|one| one.0 = name.to_string())
    }
    fn Value(&self, target: *mut BSTR) -> Result<()> {
        put_text(target, &self.with(|one| one.1.clone())?)
    }
    fn SetValue(&self, value: &BSTR) -> Result<()> {
        self.with(|one| one.1 = value.to_string())
    }
}

impl ITaskNamedValueCollection_Impl for Values_Impl {
    fn Count(&self, target: *mut i32) -> Result<()> {
        put(target, with_values(&self.0, |values| values.len())? as i32)
    }
    fn get_Item(&self, index: i32) -> Result<ITaskNamedValuePair> {
        let at = lists::from_one(index)?;
        match at < with_values(&self.0, |values| values.len())? {
            true => Ok(Pair(self.0.clone(), at).into()),
            false => fail(E_INVALIDARG),
        }
    }
    fn _NewEnum(&self) -> Result<IUnknown> {
        let count = with_values(&self.0, |values| values.len())?;
        let one = |at| ITaskNamedValuePair::from(Pair(self.0.clone(), at)).cast();
        lists::enumerate((0..count).map(one).collect::<Result<_>>()?)
    }
    fn Create(&self, name: &BSTR, value: &BSTR) -> Result<ITaskNamedValuePair> {
        let at = with_values(&self.0, |values| {
            values.push((name.to_string(), value.to_string()));
            values.len() - 1
        })?;
        Ok(Pair(self.0.clone(), at).into())
    }
    fn Remove(&self, index: i32) -> Result<()> {
        let at = lists::from_one(index)?;
        with_values(&self.0, |values| {
            (at < values.len()).then(|| values.remove(at))
        })?
        .map(drop)
        .ok_or(Error::from_hresult(E_INVALIDARG))
    }
    fn Clear(&self) -> Result<()> {
        with_values(&self.0, Vec::clear)
    }
}

/// Firing again and again.
#[implement(IRepetitionPattern)]
struct Pattern(Shared);

dispatch! {
    Pattern_Impl => IRepetitionPattern: [REPETITION_PATTERN];
    Collection_Impl => ITriggerCollection: [TRIGGER_COLLECTION];
    Time_Impl => ITimeTrigger: [TRIGGER TIME_TRIGGER];
    Boot_Impl => IBootTrigger: [TRIGGER BOOT_TRIGGER];
    Registration_Impl => IRegistrationTrigger: [TRIGGER REGISTRATION_TRIGGER];
    Idle_Impl => IIdleTrigger: [TRIGGER];
    Logon_Impl => ILogonTrigger: [TRIGGER LOGON_TRIGGER];
    Log_Impl => IEventTrigger: [TRIGGER EVENT_TRIGGER];
    Session_Impl => ISessionStateChangeTrigger: [TRIGGER SESSION_TRIGGER];
    Values_Impl => ITaskNamedValueCollection: [NAMED_VALUES];
    Pair_Impl => ITaskNamedValuePair: [NAMED_VALUE];
    Daily_Impl => IDailyTrigger: [TRIGGER DAILY_TRIGGER];
    Weekly_Impl => IWeeklyTrigger: [TRIGGER WEEKLY_TRIGGER];
    Monthly_Impl => IMonthlyTrigger: [TRIGGER MONTHLY_TRIGGER];
    MonthlyWeek_Impl => IMonthlyDOWTrigger: [TRIGGER MONTHLY_WEEK_TRIGGER];
}

impl IRepetitionPattern_Impl for Pattern_Impl {
    fn Interval(&self, target: *mut BSTR) -> Result<()> {
        let interval = Some(lock(&self.0).repetition.interval).filter(|one| *one > 0);
        put_text(target, &interval.map_or(String::new(), write_span))
    }
    fn SetInterval(&self, interval: &BSTR) -> Result<()> {
        let interval = read_span(interval)?.unwrap_or(0);
        if (1..60).contains(&interval) {
            return fail(E_INVALIDARG);
        }
        lock(&self.0).repetition.interval = interval;
        Ok(())
    }
    fn Duration(&self, target: *mut BSTR) -> Result<()> {
        let duration = lock(&self.0).repetition.duration;
        put_text(target, &duration.map_or(String::new(), write_span))
    }
    fn SetDuration(&self, duration: &BSTR) -> Result<()> {
        lock(&self.0).repetition.duration = read_span(duration)?.filter(|one| *one > 0);
        Ok(())
    }
    fn StopAtDurationEnd(&self, target: *mut VARIANT_BOOL) -> Result<()> {
        put_flag(target, lock(&self.0).repetition.stops_at_end)
    }
    fn SetStopAtDurationEnd(&self, stops: VARIANT_BOOL) -> Result<()> {
        lock(&self.0).repetition.stops_at_end = stops.as_bool();
        Ok(())
    }
}

#[implement(ITriggerCollection)]
pub struct Collection(pub Arc<State>);

impl ITriggerCollection_Impl for Collection_Impl {
    fn Count(&self, target: *mut i32) -> Result<()> {
        put(target, lock(&self.0.triggers).len() as i32)
    }
    fn get_Item(&self, index: i32) -> Result<ITrigger> {
        let triggers = lock(&self.0.triggers);
        let found = triggers.get(lists::from_one(index)?);
        object(found.ok_or(Error::from_hresult(E_INVALIDARG))?.clone())
    }
    fn _NewEnum(&self) -> Result<IUnknown> {
        let all = lock(&self.0.triggers).clone();
        lists::enumerate(
            all.into_iter()
                .map(|one| object(one)?.cast())
                .collect::<Result<_>>()?,
        )
    }
    fn Create(&self, kind: TASK_TRIGGER_TYPE2) -> Result<ITrigger> {
        let trigger = Arc::new(Mutex::new(Trigger::new(new_event(kind)?)));
        lock(&self.0.triggers).push(trigger.clone());
        object(trigger)
    }
    fn Remove(&self, index: &VARIANT) -> Result<()> {
        let mut triggers = lock(&self.0.triggers);
        let at = lists::find(index, triggers.iter().map(|one| lock(one).id.clone()))?;
        triggers.remove(at);
        Ok(())
    }
    fn Clear(&self) -> Result<()> {
        lock(&self.0.triggers).clear();
        Ok(())
    }
}
