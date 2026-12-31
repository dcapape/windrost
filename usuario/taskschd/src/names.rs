//! Calling the objects by name, which is what scripts do.
//!
//! In x64 everything that these interfaces take and give fits in eight bytes or goes by pointer.
//! So a list with the members of each one, in the order in which they are in its table, is enough
//! for a single function to call all of them. The numbers of the members are ours: whoever calls
//! has to ask for them with `GetIDsOfNames`. There is no description of the types (`ITypeInfo`).

use crate::common::*;
use Kind::*;
use std::ffi::c_void;
use std::mem::{ManuallyDrop, transmute};
use std::ptr::null_mut;
use windows::Win32::Foundation::{
    DISP_E_BADPARAMCOUNT, DISP_E_EXCEPTION, DISP_E_MEMBERNOTFOUND, DISP_E_PARAMNOTFOUND,
    DISP_E_UNKNOWNNAME,
};
use windows::Win32::System::Com::{
    DISPATCH_METHOD, DISPATCH_PROPERTYGET, DISPATCH_PROPERTYPUT, DISPATCH_PROPERTYPUTREF,
};
use windows::Win32::System::Variant::{
    VAR_CHANGE_FLAGS, VARENUM, VT_BOOL, VT_BSTR, VT_DATE, VT_DISPATCH, VT_ERROR, VT_I2, VT_I4,
    VT_UNKNOWN, VariantChangeType,
};

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Nothing,
    Number,
    Short,
    Flag,
    Date,
    Text,
    Any,
    Unknown,
    Object(&'static GUID),
}

impl Kind {
    /// The type that it has in a variant, or `None` for the variant itself.
    fn variant(self) -> Option<VARENUM> {
        Some(match self {
            Nothing | Any => return None,
            Number => VT_I4,
            Short => VT_I2,
            Flag => VT_BOOL,
            Date => VT_DATE,
            Text => VT_BSTR,
            Unknown => VT_UNKNOWN,
            Object(_) => VT_DISPATCH,
        })
    }
}

/// One of the functions of an interface.
pub struct Member {
    name: &'static str,
    /// It leaves the value of a property.
    is_put: bool,
    takes: &'static [Kind],
    gives: Kind,
}

const fn call(name: &'static str, takes: &'static [Kind], gives: Kind) -> Member {
    Member {
        name,
        is_put: false,
        takes,
        gives,
    }
}

const fn put(name: &'static str, takes: &'static [Kind; 1]) -> Member {
    Member {
        name,
        is_put: true,
        takes,
        gives: Nothing,
    }
}

/// It cannot be called by name, but it has its place.
const HIDDEN: Member = call("", &[], Nothing);

/// The members of an interface: first those of the one that it extends.
pub type Members = &'static [&'static [Member]];

/// The functions that every interface has before its own: three of `IUnknown` and four of
/// `IDispatch`.
const COMMON: usize = 7;
/// What the object is when nobody says which member: in the lists, one of them.
const DEFAULT: i32 = 0;
const ENUMERATOR: i32 = -4;
const THE_NEW_VALUE: i32 = -3;

fn number_of(members: Members, name: &str) -> Option<i32> {
    let mut all = members.iter().copied().flatten();
    // What leaves a property has the number of what gives it, which comes before.
    let at = all.position(|one| !one.name.is_empty() && one.name.eq_ignore_ascii_case(name))?;
    Some(match name.to_ascii_lowercase().as_str() {
        "item" => DEFAULT,
        "_newenum" => ENUMERATOR,
        _ => at as i32 + 1,
    })
}

/// # Safety
///
/// The pointers have to be valid, as COM guarantees.
pub unsafe fn numbers(
    members: Members,
    names: *const PCWSTR,
    count: u32,
    ids: *mut i32,
) -> Result<()> {
    if names.is_null() || ids.is_null() || count == 0 {
        return fail(E_POINTER);
    }
    // SAFETY: there are as many as it says.
    unsafe {
        // The rest are names of parameters, which cannot be used.
        for at in 1..count as usize {
            ids.add(at).write(-1);
        }
        let found = number_of(members, &String::from_utf16_lossy((*names).as_wide()));
        ids.write(found.unwrap_or(-1));
        match found {
            Some(_) if count == 1 => Ok(()),
            _ => fail(DISP_E_UNKNOWNNAME),
        }
    }
}

fn kind_of(variant: &VARIANT) -> VARENUM {
    // SAFETY: all of them have it.
    unsafe { variant.Anonymous.Anonymous.vt }
}

/// The eight bytes with the value of a variant that is not a decimal.
fn data_of(variant: &VARIANT) -> u64 {
    // SAFETY: the value is always there, whatever it is.
    unsafe {
        (&raw const variant.Anonymous.Anonymous.Anonymous)
            .cast::<u64>()
            .read()
    }
}

/// An argument that has not been given.
fn is_absent(variant: &VARIANT) -> bool {
    kind_of(variant) == VT_ERROR && data_of(variant) as u32 == DISP_E_PARAMNOTFOUND.0 as u32
}

/// An argument as the function wants it. `kept` has what has to live until it returns.
fn argument(given: Option<&VARIANT>, kind: Kind, kept: &mut Vec<Kept>) -> Result<u64> {
    let given = given.filter(|one| !is_absent(one));
    let Some(wanted) = kind.variant() else {
        // The function may change its copy, but not release it.
        let copy: [u64; 3] = match given {
            // SAFETY: it has the size of a variant.
            Some(one) => unsafe { transmute::<VARIANT, [u64; 3]>(std::ptr::read(one)) },
            None => [0; 3],
        };
        let copy = Box::new(copy);
        let pointer = copy.as_ptr() as u64;
        kept.push(Kept::Copy(copy));
        return Ok(pointer);
    };
    let given = given.ok_or(Error::from_hresult(DISP_E_BADPARAMCOUNT))?;
    let mut changed = VARIANT::default();
    // SAFETY: both are valid during the call.
    unsafe { VariantChangeType(&mut changed, given, VAR_CHANGE_FLAGS(0), wanted)? };
    let data = data_of(&changed);
    let Object(id) = kind else {
        kept.push(Kept::Value(changed));
        return Ok(data);
    };
    if data == 0 {
        return Ok(0);
    }
    let mut object = null_mut();
    // SAFETY: the variant has an object, and what is asked of it is of whoever asks.
    unsafe {
        let found = changed.Anonymous.Anonymous.Anonymous.pdispVal.as_ref();
        let found = found.ok_or(Error::from_hresult(E_INVALIDARG))?;
        found.query(id, &mut object).ok()?;
        kept.push(Kept::Object(IUnknown::from_raw(object)));
    }
    Ok(object as u64)
}

/// What is only kept to be released afterwards.
#[expect(dead_code, reason = "they are only released")]
enum Kept {
    Copy(Box<[u64; 3]>),
    Value(VARIANT),
    Object(IUnknown),
}

/// A variant with what a function has given.
fn result_of(kind: Kind, given: [u64; 3]) -> VARIANT {
    let Some(kind) = kind.variant() else {
        // SAFETY: it is a whole variant, or nothing at all.
        return unsafe { transmute::<[u64; 3], VARIANT>(given) };
    };
    let mut result = VARIANT::default();
    // SAFETY: nothing is released by writing over an empty one, and the value is of that type.
    unsafe {
        let inside: &mut ManuallyDrop<_> = &mut result.Anonymous.Anonymous;
        inside.vt = kind;
        (&raw mut inside.Anonymous).cast::<u64>().write(given[0]);
    }
    result
}

/// Calls the member with that number of an object.
///
/// # Safety
///
/// `object` has to be the interface that has those members, and the parameters, valid.
pub unsafe fn invoke(
    object: *mut c_void,
    members: Members,
    number: i32,
    flags: DISPATCH_FLAGS,
    parameters: *const DISPPARAMS,
    result: *mut VARIANT,
) -> Result<()> {
    /// The one that takes the most has seven, and the place for what it gives.
    const MOST: usize = 8;
    let is_put = flags.0 & (DISPATCH_PROPERTYPUT.0 | DISPATCH_PROPERTYPUTREF.0) != 0;
    let is_get = flags.0 & (DISPATCH_METHOD.0 | DISPATCH_PROPERTYGET.0) != 0;
    if is_put == is_get {
        return fail(E_INVALIDARG);
    }
    let mut all = members.iter().copied().flatten().enumerate();
    let found = all.find(|(_, one)| {
        one.is_put == is_put && !one.name.is_empty() && number_of(members, one.name) == Some(number)
    });
    let (slot, member) = found.ok_or(Error::from_hresult(DISP_E_MEMBERNOTFOUND))?;
    // SAFETY: the caller guarantees the parameters, which are backwards.
    let given: Vec<&VARIANT> = unsafe {
        let parameters = parameters.as_ref().ok_or(Error::from_hresult(E_POINTER))?;
        let count = parameters.cArgs as usize;
        let named = parameters.cNamedArgs;
        let is_known = match is_put {
            // The new value may have its name.
            true => named == 0 || named == 1 && *parameters.rgdispidNamedArgs == THE_NEW_VALUE,
            false => named == 0,
        };
        if !is_known {
            return fail(DISP_E_UNKNOWNNAME);
        }
        (0..count)
            .rev()
            .map(|at| &*parameters.rgvarg.add(at))
            .collect()
    };
    if given.len() > member.takes.len() {
        return fail(DISP_E_BADPARAMCOUNT);
    }
    let mut kept = Vec::new();
    let mut values = [0u64; MOST];
    for (at, kind) in member.takes.iter().enumerate() {
        values[at] = argument(given.get(at).copied(), *kind, &mut kept)?;
    }
    let mut answer = [0u64; 3];
    if member.gives != Nothing {
        values[member.takes.len()] = answer.as_mut_ptr() as u64;
    }
    let [a, b, c, d, e, f, g, h] = values;
    // SAFETY: the function is in that place of the table and takes those arguments. In x64 it is
    // whoever calls who removes them, so it does not matter that there are more.
    let status = unsafe {
        type Call = unsafe extern "system" fn(
            *mut c_void,
            u64,
            u64,
            u64,
            u64,
            u64,
            u64,
            u64,
            u64,
        ) -> HRESULT;
        let table = *object.cast::<*const *const c_void>();
        let function = transmute::<*const c_void, Call>(*table.add(COMMON + slot));
        function(object, a, b, c, d, e, f, g, h)
    };
    drop(kept);
    status.ok()?;
    let answer = result_of(member.gives, answer);
    if !result.is_null() {
        // SAFETY: the caller guarantees it, and that there is nothing in it.
        unsafe { result.write(answer) };
    }
    Ok(())
}

/// What `Invoke` says when it fails. What fails inside the function goes apart.
///
/// # Safety
///
/// The pointer has to be valid or null.
pub unsafe fn explain(result: Result<()>, exception: *mut EXCEPINFO) -> Result<()> {
    let Err(error) = result else { return Ok(()) };
    const OF_THE_CALL: u32 = 0x8002_0000;
    if error.code().0 as u32 & 0xFFFF_0000 == OF_THE_CALL || exception.is_null() {
        return Err(error);
    }
    // SAFETY: the caller guarantees it, and that there is nothing in it.
    unsafe {
        exception.write(EXCEPINFO {
            bstrSource: ManuallyDrop::new("Schedule.Service".into()),
            bstrDescription: ManuallyDrop::new(error.message().into()),
            scode: error.code().0,
            ..EXCEPINFO::default()
        })
    };
    fail(DISP_E_EXCEPTION)
}

pub const TASK_SERVICE: [Member; 9] = [
    call("GetFolder", &[Text], Object(&ITaskFolder::IID)),
    call(
        "GetRunningTasks",
        &[Number],
        Object(&IRunningTaskCollection::IID),
    ),
    call("NewTask", &[Number], Object(&ITaskDefinition::IID)),
    call("Connect", &[Any, Any, Any, Any], Nothing),
    call("Connected", &[], Flag),
    call("TargetServer", &[], Text),
    call("ConnectedUser", &[], Text),
    call("ConnectedDomain", &[], Text),
    call("HighestVersion", &[], Number),
];
pub const TASK_FOLDER: [Member; 13] = [
    call("Name", &[], Text),
    call("Path", &[], Text),
    call("GetFolder", &[Text], Object(&ITaskFolder::IID)),
    call("GetFolders", &[Number], Object(&ITaskFolderCollection::IID)),
    call("CreateFolder", &[Text, Any], Object(&ITaskFolder::IID)),
    call("DeleteFolder", &[Text, Number], Nothing),
    call("GetTask", &[Text], Object(&IRegisteredTask::IID)),
    call(
        "GetTasks",
        &[Number],
        Object(&IRegisteredTaskCollection::IID),
    ),
    call("DeleteTask", &[Text, Number], Nothing),
    call(
        "RegisterTask",
        &[Text, Text, Number, Any, Any, Number, Any],
        Object(&IRegisteredTask::IID),
    ),
    call(
        "RegisterTaskDefinition",
        &[
            Text,
            Object(&ITaskDefinition::IID),
            Number,
            Any,
            Any,
            Number,
            Any,
        ],
        Object(&IRegisteredTask::IID),
    ),
    call("GetSecurityDescriptor", &[Number], Text),
    call("SetSecurityDescriptor", &[Text, Number], Nothing),
];
pub const TASK_FOLDER_COLLECTION: [Member; 3] = [
    call("Count", &[], Number),
    call("Item", &[Any], Object(&ITaskFolder::IID)),
    call("_NewEnum", &[], Unknown),
];
pub const REGISTERED_TASK: [Member; 18] = [
    call("Name", &[], Text),
    call("Path", &[], Text),
    call("State", &[], Number),
    call("Enabled", &[], Flag),
    put("Enabled", &[Flag]),
    call("Run", &[Any], Object(&IRunningTask::IID)),
    call(
        "RunEx",
        &[Any, Number, Number, Text],
        Object(&IRunningTask::IID),
    ),
    call(
        "GetInstances",
        &[Number],
        Object(&IRunningTaskCollection::IID),
    ),
    call("LastRunTime", &[], Date),
    call("LastTaskResult", &[], Number),
    call("NumberOfMissedRuns", &[], Number),
    call("NextRunTime", &[], Date),
    call("Definition", &[], Object(&ITaskDefinition::IID)),
    call("Xml", &[], Text),
    call("GetSecurityDescriptor", &[Number], Text),
    call("SetSecurityDescriptor", &[Text, Number], Nothing),
    call("Stop", &[Number], Nothing),
    HIDDEN,
];
pub const REGISTERED_TASK_COLLECTION: [Member; 3] = [
    call("Count", &[], Number),
    call("Item", &[Any], Object(&IRegisteredTask::IID)),
    call("_NewEnum", &[], Unknown),
];
pub const RUNNING_TASK: [Member; 8] = [
    call("Name", &[], Text),
    call("InstanceGuid", &[], Text),
    call("Path", &[], Text),
    call("State", &[], Number),
    call("CurrentAction", &[], Text),
    call("Stop", &[], Nothing),
    call("Refresh", &[], Nothing),
    call("EnginePID", &[], Number),
];
pub const RUNNING_TASK_COLLECTION: [Member; 3] = [
    call("Count", &[], Number),
    call("Item", &[Any], Object(&IRunningTask::IID)),
    call("_NewEnum", &[], Unknown),
];
pub const TASK_DEFINITION: [Member; 14] = [
    call("RegistrationInfo", &[], Object(&IRegistrationInfo::IID)),
    put("RegistrationInfo", &[Object(&IRegistrationInfo::IID)]),
    call("Triggers", &[], Object(&ITriggerCollection::IID)),
    put("Triggers", &[Object(&ITriggerCollection::IID)]),
    call("Settings", &[], Object(&ITaskSettings::IID)),
    put("Settings", &[Object(&ITaskSettings::IID)]),
    call("Data", &[], Text),
    put("Data", &[Text]),
    call("Principal", &[], Object(&IPrincipal::IID)),
    put("Principal", &[Object(&IPrincipal::IID)]),
    call("Actions", &[], Object(&IActionCollection::IID)),
    put("Actions", &[Object(&IActionCollection::IID)]),
    call("XmlText", &[], Text),
    put("XmlText", &[Text]),
];
pub const REGISTRATION_INFO: [Member; 18] = [
    call("Description", &[], Text),
    put("Description", &[Text]),
    call("Author", &[], Text),
    put("Author", &[Text]),
    call("Version", &[], Text),
    put("Version", &[Text]),
    call("Date", &[], Text),
    put("Date", &[Text]),
    call("Documentation", &[], Text),
    put("Documentation", &[Text]),
    call("XmlText", &[], Text),
    put("XmlText", &[Text]),
    call("URI", &[], Text),
    put("URI", &[Text]),
    call("SecurityDescriptor", &[], Any),
    put("SecurityDescriptor", &[Any]),
    call("Source", &[], Text),
    put("Source", &[Text]),
];
pub const PRINCIPAL: [Member; 12] = [
    call("Id", &[], Text),
    put("Id", &[Text]),
    call("DisplayName", &[], Text),
    put("DisplayName", &[Text]),
    call("UserId", &[], Text),
    put("UserId", &[Text]),
    call("LogonType", &[], Number),
    put("LogonType", &[Number]),
    call("GroupId", &[], Text),
    put("GroupId", &[Text]),
    call("RunLevel", &[], Number),
    put("RunLevel", &[Number]),
];
pub const TASK_SETTINGS: [Member; 40] = [
    call("AllowDemandStart", &[], Flag),
    put("AllowDemandStart", &[Flag]),
    call("RestartInterval", &[], Text),
    put("RestartInterval", &[Text]),
    call("RestartCount", &[], Number),
    put("RestartCount", &[Number]),
    call("MultipleInstances", &[], Number),
    put("MultipleInstances", &[Number]),
    call("StopIfGoingOnBatteries", &[], Flag),
    put("StopIfGoingOnBatteries", &[Flag]),
    call("DisallowStartIfOnBatteries", &[], Flag),
    put("DisallowStartIfOnBatteries", &[Flag]),
    call("AllowHardTerminate", &[], Flag),
    put("AllowHardTerminate", &[Flag]),
    call("StartWhenAvailable", &[], Flag),
    put("StartWhenAvailable", &[Flag]),
    call("XmlText", &[], Text),
    put("XmlText", &[Text]),
    call("RunOnlyIfNetworkAvailable", &[], Flag),
    put("RunOnlyIfNetworkAvailable", &[Flag]),
    call("ExecutionTimeLimit", &[], Text),
    put("ExecutionTimeLimit", &[Text]),
    call("Enabled", &[], Flag),
    put("Enabled", &[Flag]),
    call("DeleteExpiredTaskAfter", &[], Text),
    put("DeleteExpiredTaskAfter", &[Text]),
    call("Priority", &[], Number),
    put("Priority", &[Number]),
    call("Compatibility", &[], Number),
    put("Compatibility", &[Number]),
    call("Hidden", &[], Flag),
    put("Hidden", &[Flag]),
    call("IdleSettings", &[], Object(&IIdleSettings::IID)),
    put("IdleSettings", &[Object(&IIdleSettings::IID)]),
    call("RunOnlyIfIdle", &[], Flag),
    put("RunOnlyIfIdle", &[Flag]),
    call("WakeToRun", &[], Flag),
    put("WakeToRun", &[Flag]),
    call("NetworkSettings", &[], Object(&INetworkSettings::IID)),
    put("NetworkSettings", &[Object(&INetworkSettings::IID)]),
];
pub const IDLE_SETTINGS: [Member; 8] = [
    call("IdleDuration", &[], Text),
    put("IdleDuration", &[Text]),
    call("WaitTimeout", &[], Text),
    put("WaitTimeout", &[Text]),
    call("StopOnIdleEnd", &[], Flag),
    put("StopOnIdleEnd", &[Flag]),
    call("RestartOnIdle", &[], Flag),
    put("RestartOnIdle", &[Flag]),
];
pub const ACTION_COLLECTION: [Member; 10] = [
    call("Count", &[], Number),
    call("Item", &[Number], Object(&IAction::IID)),
    call("_NewEnum", &[], Unknown),
    call("XmlText", &[], Text),
    put("XmlText", &[Text]),
    call("Create", &[Number], Object(&IAction::IID)),
    call("Remove", &[Any], Nothing),
    call("Clear", &[], Nothing),
    call("Context", &[], Text),
    put("Context", &[Text]),
];
pub const ACTION: [Member; 3] = [
    call("Id", &[], Text),
    put("Id", &[Text]),
    call("Type", &[], Number),
];
pub const EXEC_ACTION: [Member; 6] = [
    call("Path", &[], Text),
    put("Path", &[Text]),
    call("Arguments", &[], Text),
    put("Arguments", &[Text]),
    call("WorkingDirectory", &[], Text),
    put("WorkingDirectory", &[Text]),
];
pub const REPETITION_PATTERN: [Member; 6] = [
    call("Interval", &[], Text),
    put("Interval", &[Text]),
    call("Duration", &[], Text),
    put("Duration", &[Text]),
    call("StopAtDurationEnd", &[], Flag),
    put("StopAtDurationEnd", &[Flag]),
];
pub const TRIGGER_COLLECTION: [Member; 6] = [
    call("Count", &[], Number),
    call("Item", &[Number], Object(&ITrigger::IID)),
    call("_NewEnum", &[], Unknown),
    call("Create", &[Number], Object(&ITrigger::IID)),
    call("Remove", &[Any], Nothing),
    call("Clear", &[], Nothing),
];
pub const TRIGGER: [Member; 13] = [
    call("Type", &[], Number),
    call("Id", &[], Text),
    put("Id", &[Text]),
    call("Repetition", &[], Object(&IRepetitionPattern::IID)),
    put("Repetition", &[Object(&IRepetitionPattern::IID)]),
    call("ExecutionTimeLimit", &[], Text),
    put("ExecutionTimeLimit", &[Text]),
    call("StartBoundary", &[], Text),
    put("StartBoundary", &[Text]),
    call("EndBoundary", &[], Text),
    put("EndBoundary", &[Text]),
    call("Enabled", &[], Flag),
    put("Enabled", &[Flag]),
];
pub const TIME_TRIGGER: [Member; 2] = [call("RandomDelay", &[], Text), put("RandomDelay", &[Text])];
pub const BOOT_TRIGGER: [Member; 2] = [call("Delay", &[], Text), put("Delay", &[Text])];
pub const REGISTRATION_TRIGGER: [Member; 2] = [call("Delay", &[], Text), put("Delay", &[Text])];
pub const LOGON_TRIGGER: [Member; 4] = [
    call("Delay", &[], Text),
    put("Delay", &[Text]),
    call("UserId", &[], Text),
    put("UserId", &[Text]),
];
pub const EVENT_TRIGGER: [Member; 6] = [
    call("Subscription", &[], Text),
    put("Subscription", &[Text]),
    call("Delay", &[], Text),
    put("Delay", &[Text]),
    call("ValueQueries", &[], Object(&ITaskNamedValueCollection::IID)),
    put("ValueQueries", &[Object(&ITaskNamedValueCollection::IID)]),
];
pub const SESSION_TRIGGER: [Member; 6] = [
    call("Delay", &[], Text),
    put("Delay", &[Text]),
    call("UserId", &[], Text),
    put("UserId", &[Text]),
    call("StateChange", &[], Number),
    put("StateChange", &[Number]),
];
pub const NAMED_VALUES: [Member; 6] = [
    call("Count", &[], Number),
    call("Item", &[Number], Object(&ITaskNamedValuePair::IID)),
    call("_NewEnum", &[], Unknown),
    call("Create", &[Text, Text], Object(&ITaskNamedValuePair::IID)),
    call("Remove", &[Number], Nothing),
    call("Clear", &[], Nothing),
];
pub const NAMED_VALUE: [Member; 4] = [
    call("Name", &[], Text),
    put("Name", &[Text]),
    call("Value", &[], Text),
    put("Value", &[Text]),
];
pub const DAILY_TRIGGER: [Member; 4] = [
    call("DaysInterval", &[], Short),
    put("DaysInterval", &[Short]),
    call("RandomDelay", &[], Text),
    put("RandomDelay", &[Text]),
];
pub const WEEKLY_TRIGGER: [Member; 6] = [
    call("DaysOfWeek", &[], Short),
    put("DaysOfWeek", &[Short]),
    call("WeeksInterval", &[], Short),
    put("WeeksInterval", &[Short]),
    call("RandomDelay", &[], Text),
    put("RandomDelay", &[Text]),
];
pub const MONTHLY_TRIGGER: [Member; 8] = [
    call("DaysOfMonth", &[], Number),
    put("DaysOfMonth", &[Number]),
    call("MonthsOfYear", &[], Short),
    put("MonthsOfYear", &[Short]),
    call("RunOnLastDayOfMonth", &[], Flag),
    put("RunOnLastDayOfMonth", &[Flag]),
    call("RandomDelay", &[], Text),
    put("RandomDelay", &[Text]),
];
pub const MONTHLY_WEEK_TRIGGER: [Member; 10] = [
    call("DaysOfWeek", &[], Short),
    put("DaysOfWeek", &[Short]),
    call("WeeksOfMonth", &[], Short),
    put("WeeksOfMonth", &[Short]),
    call("MonthsOfYear", &[], Short),
    put("MonthsOfYear", &[Short]),
    call("RunOnLastWeekOfMonth", &[], Flag),
    put("RunOnLastWeekOfMonth", &[Flag]),
    call("RandomDelay", &[], Text),
    put("RandomDelay", &[Text]),
];
