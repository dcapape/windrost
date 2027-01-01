//! The queues, which give the requests to the driver: one at a time, all of them, or when it asks for
//! them. Meanwhile they can be cancelled.

use crate::device::{self, Own as Device};
use crate::locks::{self, Guarded, Lock};
use crate::nt::{self, *};
use crate::object::{self, Body, Handle, Kind, Scope, Settings, body};
use crate::request::{self, Parameters, Request};
use crate::work::{self, Work};
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr::null_mut;

type Simple = unsafe extern "win64" fn(Handle, Handle);
type Sized = unsafe extern "win64" fn(Handle, Handle, usize);
type Control = unsafe extern "win64" fn(Handle, Handle, usize, usize, u32);
type Stop = unsafe extern "win64" fn(Handle, Handle, u32);
/// The driver is told that the queue has got to a state.
type Reached = unsafe extern "win64" fn(Handle, *mut c_void);

/// `WDF_IO_QUEUE_CONFIG`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Config {
    size: u32,
    dispatch: u32,
    /// Of no, yes, and as always.
    is_managed: u32,
    allows_empty: u8,
    is_default: u8,
    any: Option<Simple>,
    read: Option<Sized>,
    write: Option<Sized>,
    control: Option<Control>,
    internal_control: Option<Control>,
    stop: Option<Stop>,
    resume: Option<Simple>,
    cancelled: Option<Simple>,
    /// How many at a time, if there are several. Zero and -1 are without a limit.
    limit: u32,
    driver: Handle,
}

mod dispatching {
    pub const SEQUENTIAL: u32 = 1;
    // The second one is all at once.
    pub const MANUAL: u32 = 3;
}

/// What is waited for.
#[derive(Clone, Copy, PartialEq)]
enum Goal {
    /// The driver does not have any.
    Given,
    /// There are none.
    Empty,
}

struct State {
    waiting: VecDeque<Handle>,
    /// Those that the driver has.
    given: Vec<Handle>,
    accepts: bool,
    dispatches: bool,
    /// The device is off.
    is_held: bool,
    /// The device is going away, or has stopped.
    is_closed: bool,
    /// The threads that are giving requests.
    givers: Vec<u64>,
    ready: Option<(Reached, *mut c_void)>,
    goals: Vec<(Goal, Reached, *mut c_void)>,
}

pub struct Queue {
    config: Config,
    device: Handle,
    is_managed: bool,
    state: Guarded<State>,
    pub lock: Lock,
    work: Work,
}

impl Body for Queue {
    const KIND: Kind = Kind::Queue;

    unsafe fn dispose(&self, own: Handle) {
        purge(own);
        self.work.flush();
        let device = body::<Device>(self.device);
        device.queues.lock().retain(|&one| one != own);
        if device.default_queue.get() == own {
            device.default_queue.set(null_mut());
        }
        for place in &mut *device.routes.get() {
            if *place == own {
                *place = null_mut();
            }
        }
    }
}

pub unsafe extern "win64" fn create(
    _: Handle,
    device: Handle,
    config: *const Config,
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    let config = object::read(config);
    let owner = body::<Device>(device);
    if !(dispatching::SEQUENTIAL..=dispatching::MANUAL).contains(&config.dispatch) {
        return INVALID_PARAMETER;
    }
    if config.is_default != 0 && !owner.default_queue.get().is_null() {
        return UNSUCCESSFUL;
    }
    let is_managed = match config.is_managed {
        0 => false,
        1 => true,
        _ => !owner.options.is_filter,
    };
    let is_managed = is_managed && !owner.bus.is_null();
    let own = Queue {
        config,
        device,
        is_managed,
        state: Guarded::new(State {
            waiting: VecDeque::new(),
            given: Vec::new(),
            accepts: true,
            dispatches: true,
            is_held: is_managed && !owner.phase.is_on(),
            is_closed: false,
            givers: Vec::new(),
            ready: None,
            goals: Vec::new(),
        }),
        lock: Lock::new(object::will_be_passive(device, settings)),
        work: Work::new(),
    };
    let queue = match object::create_under(device, settings, own) {
        Ok(queue) => queue,
        Err(error) => return error,
    };
    body::<Queue>(queue).lock.prepare();
    owner.queues.lock().push(queue);
    if config.is_default != 0 {
        owner.default_queue.set(queue);
    }
    if !result.is_null() {
        *result = queue;
    }
    SUCCESS
}

// The requests arrive.

/// From a program, or from the driver above. `file`, when it is being opened.
pub unsafe fn arrive(device: Handle, irp: *mut Irp, file: Handle) -> i32 {
    let own = body::<Device>(device);
    let major = (*(*irp).stack).major;
    if find(own, major).is_null() && file_create(own, major).is_none() {
        return crate::pnp::pass_or(device, irp, INVALID_DEVICE_REQUEST);
    }
    let request = match request::from_irp(device, irp, file) {
        Ok(request) => request,
        Err(error) => {
            if !file.is_null() {
                device::forget_file(device, file);
            }
            return Irp::finish(irp, error, 0);
        }
    };
    Irp::mark_pending(irp);
    match (file_create(own, major), own.options.in_caller) {
        (Some(create), _) => {
            let turn = match (*device).scope {
                Scope::Device => &raw const own.lock,
                _ => core::ptr::null(),
            };
            locks::with(turn, || create(device, request, file));
        }
        (None, Some(call)) => call(device, request),
        (None, None) => {
            enqueue(null_mut(), device, request);
        }
    }
    PENDING
}

unsafe fn file_create(
    device: &Device,
    major: u8,
) -> Option<unsafe extern "win64" fn(Handle, Handle, Handle)> {
    device
        .options
        .files
        .filter(|_| major == major::CREATE)?
        .create
}

unsafe fn find(device: &Device, major: u8) -> Handle {
    let routed = (*device.routes.get())[usize::from(major)];
    if routed.is_null() && major != major::CREATE {
        device.default_queue.get()
    } else {
        routed
    }
}

/// `WdfDeviceEnqueueRequest`.
pub unsafe extern "win64" fn enqueue(_: Handle, device: Handle, request: Handle) -> i32 {
    let irp = body::<Request>(request).irp();
    let queue = find(body::<Device>(device), (*(*irp).stack).major);
    if queue.is_null() {
        request::finish(request, INVALID_DEVICE_REQUEST, 0);
        return INVALID_DEVICE_REQUEST;
    }
    let config = &body::<Queue>(queue).config;
    let parameters = Parameters::of(irp);
    if parameters.is_empty_transfer() && config.allows_empty == 0 {
        request::finish(request, SUCCESS, 0);
        return SUCCESS;
    }
    let status = put(queue, request, false);
    if !is_good(status) {
        request::finish(request, status, 0);
    }
    status
}

/// Leaves it waiting. If it returns an error, it is still of whoever had it.
unsafe fn put(queue: Handle, request: Handle, is_first: bool) -> i32 {
    let (own, body_of) = (body::<Queue>(queue), body::<Request>(request));
    let irp = body_of.irp();
    let (is_cancelled, ready) = {
        let mut state = own.state.lock();
        if (!state.accepts || state.is_closed) && !is_first {
            return INVALID_DEVICE_STATE;
        }
        let was_empty = state.waiting.is_empty();
        body_of.queue.set(queue);
        if is_first {
            state.waiting.push_front(request);
        } else {
            state.waiting.push_back(request);
        }
        (*irp).driver_context[0] = request.cast();
        Irp::set_cancel(irp, Some(cancel_waiting));
        // It may have been cancelled before there was anything to call.
        let is_cancelled = Irp::is_cancelled(irp) && Irp::set_cancel(irp, None).is_some();
        if is_cancelled {
            state.waiting.retain(|&one| one != request);
        }
        let ready = state.ready.filter(|_| was_empty && !is_cancelled);
        (is_cancelled, ready)
    };
    if is_cancelled {
        end_cancelled(queue, request);
        return SUCCESS;
    }
    if let Some((call, context)) = ready {
        tell(queue, call, context);
    }
    give(queue);
    SUCCESS
}

unsafe extern "win64" fn cancel_waiting(_: *mut nt::Device, irp: *mut Irp) {
    IoReleaseCancelSpinLock((*irp).cancel_irql);
    let request: Handle = (*irp).driver_context[0].cast();
    let queue = body::<Request>(request).queue.get();
    object::refer(queue);
    body::<Queue>(queue)
        .state
        .lock()
        .waiting
        .retain(|&one| one != request);
    end_cancelled(queue, request);
    settle(queue);
    object::leave(queue);
}

/// The driver may want to know of those that it has already had.
unsafe fn end_cancelled(queue: Handle, request: Handle) {
    let (own, body_of) = (body::<Queue>(queue), body::<Request>(request));
    match own.config.cancelled.filter(|_| body_of.was_given.get()) {
        Some(call) => {
            own.state.lock().given.push(request);
            locks::with(object::turn(queue), || call(queue, request));
        }
        None => {
            body_of.queue.set(null_mut());
            request::finish(request, CANCELLED, 0);
        }
    }
}

// They are given to the driver.

impl State {
    fn can_give(&self, config: &Config) -> bool {
        let limit = match config.dispatch {
            dispatching::SEQUENTIAL => 1,
            dispatching::MANUAL => 0,
            _ if config.limit == 0 => usize::MAX,
            _ => config.limit as usize,
        };
        self.dispatches && !self.is_held && self.given.len() < limit
    }

    /// The first one that is not being cancelled, which goes on to be of the driver.
    unsafe fn take(&mut self, mut wanted: impl FnMut(Handle) -> bool) -> Option<Handle> {
        let mut at = 0;
        while at < self.waiting.len() {
            let request = self.waiting[at];
            if !wanted(request) {
                at += 1;
                continue;
            }
            self.waiting.remove(at);
            let body_of = body::<Request>(request);
            if Irp::set_cancel(body_of.irp(), None).is_some() {
                body_of.is_acknowledged.set(false);
                self.given.push(request);
                return Some(request);
            }
            // Whoever is cancelling it ends it.
        }
        None
    }
}

/// Gives all those that it can.
unsafe fn give(queue: Handle) {
    unsafe extern "win64" fn later(queue: *mut c_void) {
        let queue: Handle = queue.cast();
        body::<Queue>(queue).work.run(queue, || give(queue));
    }
    let own = body::<Queue>(queue);
    let thread = KeGetCurrentThread();
    {
        let mut state = own.state.lock();
        if state.waiting.is_empty() || !state.can_give(&own.config) {
            return;
        }
        // The loop of below, further up in the stack, will go on.
        let is_giving = match own.config.dispatch {
            dispatching::SEQUENTIAL => !state.givers.is_empty(),
            _ => state.givers.contains(&thread),
        };
        if is_giving {
            return;
        }
        state.givers.push(thread);
    }
    let turn = object::turn(queue);
    let has_turn = !turn.is_null() && (*turn).is_own();
    if has_turn || (*queue).is_passive && KeGetCurrentIrql() != 0 {
        own.state.lock().givers.retain(|&one| one != thread);
        own.work.queue(later, queue);
        return;
    }
    object::refer(queue);
    loop {
        let next = {
            let mut state = own.state.lock();
            let next = if state.can_give(&own.config) {
                state.take(|_| true)
            } else {
                None
            };
            if next.is_none() {
                state.givers.retain(|&one| one != thread);
            }
            next
        };
        let Some(request) = next else { break };
        body::<Request>(request).was_given.set(true);
        deliver(queue, own, turn, request);
    }
    object::leave(queue);
}

unsafe fn deliver(queue: Handle, own: &Queue, turn: *const Lock, request: Handle) {
    let config = &own.config;
    let parameters = Parameters::of(body::<Request>(request).irp());
    let [first, second, third, _] = parameters.values;
    let sizes = (first as usize, second as usize, third as u32);
    locks::with(turn, || {
        match parameters.kind as u8 {
            major::READ if let Some(read) = config.read => read(queue, request, sizes.0),
            major::WRITE if let Some(write) = config.write => write(queue, request, sizes.0),
            major::CONTROL if let Some(call) = config.control => {
                call(queue, request, sizes.0, sizes.1, sizes.2);
            }
            major::INTERNAL_CONTROL if let Some(call) = config.internal_control => {
                call(queue, request, sizes.0, sizes.1, sizes.2);
            }
            _ => match config.any {
                Some(any) => any(queue, request),
                None => request::finish(request, INVALID_DEVICE_REQUEST, 0),
            },
        };
    });
}

/// The driver does not have it any more: it has ended, or it is in another place.
pub unsafe fn gone(queue: Handle, request: Handle) {
    body::<Queue>(queue)
        .state
        .lock()
        .given
        .retain(|&one| one != request);
    settle(queue);
    give(queue);
}

unsafe fn tell(queue: Handle, call: Reached, context: *mut c_void) {
    let turn = object::turn(queue);
    if turn.is_null() || (*turn).is_own() {
        call(queue, context);
    } else {
        locks::with(turn, || call(queue, context));
    }
}

/// Tells of the states that it has got to.
unsafe fn settle(queue: Handle) {
    let mut reached = Vec::new();
    {
        let mut state = body::<Queue>(queue).state.lock();
        let State {
            waiting,
            given,
            goals,
            ..
        } = &mut *state;
        goals.retain(|&(goal, call, context)| {
            let is_reached = given.is_empty() && (goal == Goal::Given || waiting.is_empty());
            if is_reached {
                reached.push((call, context));
            }
            !is_reached
        });
    }
    for (call, context) in reached {
        tell(queue, call, context);
    }
}

unsafe fn reach(
    queue: Handle,
    goal: Goal,
    call: Option<Reached>,
    context: *mut c_void,
    change: impl FnOnce(&mut State),
) {
    {
        let mut state = body::<Queue>(queue).state.lock();
        change(&mut state);
        if let Some(call) = call {
            state.goals.push((goal, call, context));
        }
    }
    settle(queue);
}

unsafe fn wait_for(queue: Handle, goal: Goal) {
    loop {
        {
            let state = body::<Queue>(queue).state.lock();
            if state.given.is_empty() && (goal == Goal::Given || state.waiting.is_empty()) {
                return;
            }
        }
        work::pause();
    }
}

/// Cancels those that wait, and those that the driver has said that can be.
unsafe fn cancel_all(queue: Handle) {
    loop {
        // So that it is the driver that is not told, they are taken out here.
        let next = {
            let mut state = body::<Queue>(queue).state.lock();
            let next = state.take(|_| true);
            if let Some(request) = next {
                state.given.retain(|&one| one != request);
            }
            next
        };
        let Some(request) = next else { break };
        end_cancelled(queue, request);
    }
    let given = {
        let state = body::<Queue>(queue).state.lock();
        for &one in &state.given {
            object::refer(one);
        }
        state.given.clone()
    };
    for request in given {
        request::cancel_if_marked(request);
        object::leave(request);
    }
}

unsafe fn purge(queue: Handle) {
    body::<Queue>(queue).state.lock().accepts = false;
    cancel_all(queue);
    wait_for(queue, Goal::Empty);
}

// What happens to the device.

unsafe fn all(device: &Device) -> Vec<Handle> {
    device.queues.lock().clone()
}

pub unsafe fn resume_all(device: &Device) {
    for queue in all(device) {
        let own = body::<Queue>(queue);
        own.state.lock().is_closed = false;
        if !own.is_managed {
            continue;
        }
        let kept: Vec<Handle> = {
            let mut state = own.state.lock();
            state.is_held = false;
            let given = state.given.iter().copied();
            given
                .filter(|&one| body::<Request>(one).is_acknowledged.replace(false))
                .collect()
        };
        for request in kept {
            if let Some(resume) = own.config.resume {
                locks::with(object::turn(queue), || resume(queue, request));
            }
        }
        let ready = {
            let state = own.state.lock();
            state.ready.filter(|_| !state.waiting.is_empty())
        };
        if let Some((call, context)) = ready {
            tell(queue, call, context);
        }
        give(queue);
    }
}

/// Nothing more is given, and the driver leaves what it has.
pub unsafe fn hold_all(device: &Device, is_final: bool) {
    const SUSPENDS: u32 = 1;
    const PURGES: u32 = 2;
    const CANCELABLE: u32 = 0x1000_0000;
    let queues = all(device);
    for &queue in &queues {
        let own = body::<Queue>(queue);
        if !own.is_managed {
            continue;
        }
        let given = {
            let mut state = own.state.lock();
            state.is_held = true;
            state.is_closed |= is_final;
            for &one in &state.given {
                object::refer(one);
            }
            state.given.clone()
        };
        for request in given {
            if body::<Request>(request).queue.get() != queue {
                // It has just ended.
            } else if let Some(stop) = own.config.stop {
                let mut flags = if is_final { PURGES } else { SUSPENDS };
                if body::<Request>(request).is_marked() {
                    flags |= CANCELABLE;
                }
                locks::with(object::turn(queue), || stop(queue, request, flags));
            } else if is_final {
                request::cancel_if_marked(request);
            }
            object::leave(request);
        }
    }
    for &queue in &queues {
        let own = body::<Queue>(queue);
        if !own.is_managed {
            continue;
        }
        loop {
            let is_still = {
                let state = own.state.lock();
                let mut given = state.given.iter();
                given.all(|&one| body::<Request>(one).is_acknowledged.get())
            };
            if is_still {
                break;
            }
            work::pause();
        }
    }
}

pub unsafe fn purge_all(device: &Device) {
    for queue in all(device) {
        body::<Queue>(queue).state.lock().is_closed = true;
        cancel_all(queue);
        wait_for(queue, Goal::Empty);
    }
}

// What the drivers call.

pub unsafe extern "win64" fn get_state(
    _: Handle,
    queue: Handle,
    waiting: *mut u32,
    given: *mut u32,
) -> u32 {
    let state = body::<Queue>(queue).state.lock();
    if !waiting.is_null() {
        *waiting = state.waiting.len() as u32;
    }
    if !given.is_null() {
        *given = state.given.len() as u32;
    }
    [
        state.accepts,
        state.dispatches,
        state.waiting.is_empty(),
        state.given.is_empty(),
        state.is_held,
    ]
    .iter()
    .enumerate()
    .fold(0, |bits, (at, &is_on)| bits | u32::from(is_on) << at)
}

pub unsafe extern "win64" fn get_device(_: Handle, queue: Handle) -> Handle {
    body::<Queue>(queue).device
}

pub unsafe extern "win64" fn start(_: Handle, queue: Handle) {
    let ready = {
        let mut state = body::<Queue>(queue).state.lock();
        state.accepts = true;
        state.dispatches = true;
        state.ready.filter(|_| !state.waiting.is_empty())
    };
    if let Some((call, context)) = ready {
        tell(queue, call, context);
    }
    give(queue);
}

pub unsafe extern "win64" fn stop(
    _: Handle,
    queue: Handle,
    call: Option<Reached>,
    context: *mut c_void,
) {
    reach(queue, Goal::Given, call, context, |state| {
        state.dispatches = false;
    });
}

pub unsafe extern "win64" fn stop_and_wait(globals: Handle, queue: Handle) {
    stop(globals, queue, None, null_mut());
    wait_for(queue, Goal::Given);
}

pub unsafe extern "win64" fn drain(
    _: Handle,
    queue: Handle,
    call: Option<Reached>,
    context: *mut c_void,
) {
    reach(queue, Goal::Empty, call, context, |state| {
        state.accepts = false;
    });
}

pub unsafe extern "win64" fn drain_and_wait(globals: Handle, queue: Handle) {
    drain(globals, queue, None, null_mut());
    wait_for(queue, Goal::Empty);
}

pub unsafe extern "win64" fn purge_queue(
    _: Handle,
    queue: Handle,
    call: Option<Reached>,
    context: *mut c_void,
) {
    body::<Queue>(queue).state.lock().accepts = false;
    cancel_all(queue);
    reach(queue, Goal::Empty, call, context, |_| {});
}

pub unsafe extern "win64" fn purge_and_wait(_: Handle, queue: Handle) {
    purge(queue);
}

pub unsafe extern "win64" fn stop_and_purge(
    _: Handle,
    queue: Handle,
    call: Option<Reached>,
    context: *mut c_void,
) {
    body::<Queue>(queue).state.lock().dispatches = false;
    cancel_all(queue);
    reach(queue, Goal::Given, call, context, |_| {});
}

pub unsafe extern "win64" fn stop_and_purge_and_wait(globals: Handle, queue: Handle) {
    stop_and_purge(globals, queue, None, null_mut());
    wait_for(queue, Goal::Given);
}

pub unsafe extern "win64" fn notify(
    _: Handle,
    queue: Handle,
    call: Option<Reached>,
    context: *mut c_void,
) -> i32 {
    let mut state = body::<Queue>(queue).state.lock();
    if call.is_some() == state.ready.is_some() {
        return INVALID_DEVICE_REQUEST;
    }
    state.ready = call.map(|call| (call, context));
    SUCCESS
}

unsafe fn retrieve(
    queue: Handle,
    result: *mut Handle,
    otherwise: i32,
    wanted: impl FnMut(Handle) -> bool,
) -> i32 {
    *result = null_mut();
    let mut state = body::<Queue>(queue).state.lock();
    if !state.dispatches || state.is_held {
        return WDF_PAUSED;
    }
    match state.take(wanted) {
        Some(request) => {
            body::<Request>(request).was_given.set(true);
            *result = request;
            SUCCESS
        }
        None => otherwise,
    }
}

pub unsafe extern "win64" fn next(_: Handle, queue: Handle, result: *mut Handle) -> i32 {
    retrieve(queue, result, NO_MORE_ENTRIES, |_| true)
}

pub unsafe extern "win64" fn next_of_file(
    _: Handle,
    queue: Handle,
    file: Handle,
    result: *mut Handle,
) -> i32 {
    retrieve(queue, result, NO_MORE_ENTRIES, |one| {
        request::file(one) == file
    })
}

pub unsafe extern "win64" fn retrieve_found(
    _: Handle,
    queue: Handle,
    found: Handle,
    result: *mut Handle,
) -> i32 {
    retrieve(queue, result, NOT_FOUND, |one| one == found)
}

/// It stays in the queue: the driver looks at it, and then may ask for it.
pub unsafe extern "win64" fn find_request(
    _: Handle,
    queue: Handle,
    after: Handle,
    file: Handle,
    parameters: *mut Parameters,
    result: *mut Handle,
) -> i32 {
    *result = null_mut();
    let state = body::<Queue>(queue).state.lock();
    if !state.dispatches || state.is_held {
        return WDF_PAUSED;
    }
    let mut left = state.waiting.iter().copied();
    if !after.is_null() && !left.any(|one| one == after) {
        return NOT_FOUND;
    }
    let Some(found) = left.find(|&one| file.is_null() || request::file(one) == file) else {
        return NO_MORE_ENTRIES;
    };
    object::refer(found);
    if !parameters.is_null() {
        Parameters::of(body::<Request>(found).irp()).write(parameters);
    }
    *result = found;
    SUCCESS
}

// What is done with a request that the driver has.

pub unsafe extern "win64" fn forward(_: Handle, request: Handle, target: Handle) -> i32 {
    let body_of = body::<Request>(request);
    let before = body_of.queue.get();
    if before == target {
        return INVALID_DEVICE_REQUEST;
    }
    if !before.is_null() {
        object::refer(before);
    }
    let status = put(target, request, false);
    if !before.is_null() {
        // If it has not gone in, it is still of the one before.
        if is_good(status) {
            gone(before, request);
        }
        object::leave(before);
    }
    status
}

pub unsafe extern "win64" fn requeue(_: Handle, request: Handle) -> i32 {
    let queue = body::<Request>(request).queue.get();
    if queue.is_null() || body::<Queue>(queue).config.dispatch != dispatching::MANUAL {
        return INVALID_DEVICE_REQUEST;
    }
    return_first(queue, request)
}

unsafe fn return_first(queue: Handle, request: Handle) -> i32 {
    object::refer(queue);
    let own = body::<Queue>(queue);
    own.state.lock().given.retain(|&one| one != request);
    let status = put(queue, request, true);
    settle(queue);
    object::leave(queue);
    status
}

pub unsafe extern "win64" fn acknowledge(_: Handle, request: Handle, returns: u8) {
    let body_of = body::<Request>(request);
    let queue = body_of.queue.get();
    if returns != 0 && !queue.is_null() {
        return_first(queue, request);
    } else {
        body_of.is_acknowledged.set(true);
    }
}
