//! Events, and the queues that keep them until someone asks for them.

use crate::attributes::Store;
use crate::common::*;
use crate::has_attributes;
use crate::work;
use std::collections::VecDeque;

#[implement(IMFMediaEvent)]
pub struct Event {
    store: Store,
    kind: u32,
    extended: GUID,
    status: HRESULT,
    value: Payload,
}

/// What an event carries. Each one who asks for it gets a copy.
#[derive(Clone)]
pub enum Payload {
    Nothing,
    Plain(Variant),
    Object(IUnknown),
}

impl Payload {
    pub fn object(object: &impl Interface) -> Self {
        object.cast().map_or(Self::Nothing, Self::Object)
    }

    pub fn time(time: i64) -> Self {
        Self::Plain(Variant::time(time))
    }

    pub unsafe fn read(value: *const PROPVARIANT) -> Self {
        // SAFETY: the caller guarantees it.
        let value = unsafe { Variant::read(value) };
        match value.kind {
            Variant::EMPTY => Self::Nothing,
            Variant::UNKNOWN => {
                let object = value.data[0] as *mut c_void;
                // SAFETY: the same.
                let object = unsafe { IUnknown::from_raw_borrowed(&object) };
                object.map_or(Self::Nothing, |object| Self::Object(object.clone()))
            }
            _ => Self::Plain(value),
        }
    }
}

has_attributes! { Event_Impl }

impl IMFMediaEvent_Impl for Event_Impl {
    fn GetType(&self) -> Result<u32> {
        Ok(self.kind)
    }
    fn GetExtendedType(&self) -> Result<GUID> {
        Ok(self.extended)
    }
    fn GetStatus(&self) -> Result<HRESULT> {
        Ok(self.status)
    }
    fn GetValue(&self) -> Result<PROPVARIANT> {
        Ok(match &self.value {
            Payload::Nothing => Variant::empty(),
            Payload::Plain(value) => *value,
            Payload::Object(object) => {
                Variant::new(Variant::UNKNOWN, object.clone().into_raw() as u64)
            }
        }
        .into_windows())
    }
}

pub fn event(kind: MF_EVENT_TYPE, status: HRESULT, value: Payload) -> IMFMediaEvent {
    let (store, kind) = (Store::default(), kind.0 as u32);
    Event {
        store,
        kind,
        extended: GUID::zeroed(),
        status,
        value,
    }
    .into()
}

/// The object that an event carries.
pub fn object_of(event: &IMFMediaEvent) -> Option<IUnknown> {
    // SAFETY: a call to an object.
    let value = unsafe { event.GetValue().ok()? };
    // SAFETY: it is valid until it is dropped.
    let raw = unsafe { Variant::read(&value) };
    if raw.kind != Variant::UNKNOWN {
        return None;
    }
    let object = raw.data[0] as *mut c_void;
    // SAFETY: `value` still has it.
    unsafe { IUnknown::from_raw_borrowed(&object).cloned() }
}

#[derive(Default)]
struct State {
    events: VecDeque<IMFMediaEvent>,
    /// Who is waiting to be called.
    waiting: Option<IMFAsyncResult>,
    is_over: bool,
}

/// The queue, for those who have it inside.
#[derive(Default)]
pub struct Events {
    state: Mutex<State>,
    arrived: Condvar,
}

impl Events {
    pub fn put(&self, event: IMFMediaEvent) -> Result<()> {
        let mut state = lock(&self.state);
        if state.is_over {
            return fail(MF_E_SHUTDOWN);
        }
        state.events.push_back(event);
        let waiting = state.waiting.take();
        drop(state);
        self.arrived.notify_all();
        match waiting {
            Some(result) => work::invoke(&result),
            None => Ok(()),
        }
    }

    pub fn send(&self, kind: MF_EVENT_TYPE, value: Payload) {
        let _ = self.put(event(kind, HRESULT(0), value));
    }

    pub fn send_error(&self, kind: MF_EVENT_TYPE, status: HRESULT) {
        let _ = self.put(event(kind, status, Payload::Nothing));
    }

    pub unsafe fn raw_put(
        &self,
        kind: u32,
        extended: *const GUID,
        status: HRESULT,
        value: *const PROPVARIANT,
    ) -> Result<()> {
        // SAFETY: the caller guarantees the pointers.
        self.put(unsafe { raw_event(kind, extended, status, value) })
    }

    pub fn get(&self, does_not_wait: bool) -> Result<IMFMediaEvent> {
        let mut state = lock(&self.state);
        loop {
            if let Some(event) = state.events.pop_front() {
                return Ok(event);
            }
            if state.is_over {
                return fail(MF_E_SHUTDOWN);
            }
            if does_not_wait {
                return fail(MF_E_NO_EVENTS_AVAILABLE);
            }
            if state.waiting.is_some() {
                return fail(MF_E_MULTIPLE_SUBSCRIBERS);
            }
            state = self
                .arrived
                .wait(state)
                .unwrap_or_else(|broken| broken.into_inner());
        }
    }

    pub fn begin(&self, callback: Ref<IMFAsyncCallback>, about: Ref<IUnknown>) -> Result<()> {
        let callback = callback.ok()?;
        let mut state = lock(&self.state);
        if state.is_over {
            return fail(MF_E_SHUTDOWN);
        }
        if let Some(waiting) = &state.waiting {
            let own = waiting.cast_object_ref::<work::AsyncResult>()?;
            let is_same = own.callback.as_ref() == Some(callback);
            return fail(if is_same {
                MF_S_MULTIPLE_BEGIN
            } else {
                MF_E_MULTIPLE_BEGIN
            });
        }
        let result = work::result(None, Some(callback.clone()), about.cloned());
        if state.events.is_empty() {
            state.waiting = Some(result);
            return Ok(());
        }
        drop(state);
        work::invoke(&result)
    }

    pub fn end(&self, result: Ref<IMFAsyncResult>) -> Result<IMFMediaEvent> {
        // SAFETY: a call to an object.
        unsafe { result.ok()?.GetStatus()? };
        self.get(true)
    }

    pub fn close(&self) {
        let mut state = lock(&self.state);
        state.is_over = true;
        let waiting = state.waiting.take();
        let events = std::mem::take(&mut state.events);
        drop(state);
        drop(events);
        self.arrived.notify_all();
        // It is told, so that it does not wait for ever.
        if let Some(result) = waiting {
            // SAFETY: a call to an object.
            let _ = unsafe { result.SetStatus(MF_E_SHUTDOWN) };
            let _ = work::invoke(&result);
        }
    }
}

unsafe fn raw_event(
    kind: u32,
    extended: *const GUID,
    status: HRESULT,
    value: *const PROPVARIANT,
) -> IMFMediaEvent {
    // SAFETY: the caller guarantees the pointers.
    let (extended, value) = unsafe {
        let extended = extended.as_ref().copied().unwrap_or_default();
        (extended, Payload::read(value))
    };
    Event {
        store: Store::default(),
        kind,
        extended,
        status,
        value,
    }
    .into()
}

/// Makes an object that has some `events` be an `IMFMediaEventGenerator`.
#[macro_export]
macro_rules! has_events {
    ($($object:ident)*) => { $(
        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        impl IMFMediaEventGenerator_Impl for $object {
            fn GetEvent(
                &self,
                flags: MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS,
            ) -> Result<IMFMediaEvent> {
                self.events.get(flags.0 & 1 != 0)
            }
            fn BeginGetEvent(
                &self,
                callback: Ref<IMFAsyncCallback>,
                state: Ref<IUnknown>,
            ) -> Result<()> {
                self.events.begin(callback, state)
            }
            fn EndGetEvent(&self, result: Ref<IMFAsyncResult>) -> Result<IMFMediaEvent> {
                self.events.end(result)
            }
            fn QueueEvent(
                &self,
                kind: u32,
                extended: *const GUID,
                status: HRESULT,
                value: *const PROPVARIANT,
            ) -> Result<()> {
                // SAFETY: the caller guarantees the pointers.
                unsafe { self.events.raw_put(kind, extended, status, value) }
            }
        }
    )* };
}

#[implement(IMFMediaEventQueue)]
#[derive(Default)]
struct EventQueue {
    events: Events,
}

impl IMFMediaEventQueue_Impl for EventQueue_Impl {
    fn GetEvent(&self, flags: u32) -> Result<IMFMediaEvent> {
        self.events.get(flags & 1 != 0)
    }
    fn BeginGetEvent(&self, callback: Ref<IMFAsyncCallback>, state: Ref<IUnknown>) -> Result<()> {
        self.events.begin(callback, state)
    }
    fn EndGetEvent(&self, result: Ref<IMFAsyncResult>) -> Result<IMFMediaEvent> {
        self.events.end(result)
    }
    fn QueueEvent(&self, event: Ref<IMFMediaEvent>) -> Result<()> {
        self.events.put(event.ok()?.clone())
    }
    fn QueueEventParamVar(
        &self,
        kind: u32,
        extended: *const GUID,
        status: HRESULT,
        value: *const PROPVARIANT,
    ) -> Result<()> {
        // SAFETY: the caller guarantees the pointers.
        unsafe { self.events.raw_put(kind, extended, status, value) }
    }
    fn QueueEventParamUnk(
        &self,
        kind: u32,
        extended: *const GUID,
        status: HRESULT,
        object: Ref<IUnknown>,
    ) -> Result<()> {
        // SAFETY: the caller guarantees the pointers.
        let extended = unsafe { extended.as_ref().copied().unwrap_or_default() };
        let value = object.cloned().map_or(Payload::Nothing, Payload::Object);
        let store = Store::default();
        self.events.put(
            Event {
                store,
                kind,
                extended,
                status,
                value,
            }
            .into(),
        )
    }
    fn Shutdown(&self) -> Result<()> {
        self.events.close();
        Ok(())
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateEventQueue(target: *mut *mut c_void) -> HRESULT {
    let queue: IMFMediaEventQueue = EventQueue::default().into();
    guard(|| unsafe { give(target, queue) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateMediaEvent(
    kind: u32,
    extended: *const GUID,
    status: HRESULT,
    value: *const PROPVARIANT,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| unsafe { give(target, raw_event(kind, extended, status, value)) })
}
