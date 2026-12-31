//! The definition of a task, which a program fills in before registering it.

use crate::common::*;
use crate::{lists, triggers};
use ordenes::tasks::Task;
use ordenes::tasks::definition::{Action, INSTANCES, Settings as Values};

/// What there is of a definition. Each trigger and each action can be in the hands of the program.
pub struct State {
    pub task: Mutex<Task>,
    pub triggers: Mutex<Vec<triggers::Shared>>,
    actions: Mutex<Vec<Arc<Mutex<Action>>>>,
}

impl State {
    pub fn new(task: Task) -> Arc<Self> {
        let own = Arc::new(Self {
            task: Mutex::default(),
            triggers: Mutex::default(),
            actions: Mutex::default(),
        });
        own.set(task);
        own
    }

    fn set(&self, mut task: Task) {
        let triggers = std::mem::take(&mut task.triggers).into_iter();
        *lock(&self.triggers) = triggers.map(|one| Arc::new(Mutex::new(one))).collect();
        let actions = std::mem::take(&mut task.actions).into_iter();
        *lock(&self.actions) = actions.map(|one| Arc::new(Mutex::new(one))).collect();
        *lock(&self.task) = task;
    }

    pub fn whole(&self) -> Task {
        Task {
            triggers: lock(&self.triggers)
                .iter()
                .map(|one| lock(one).clone())
                .collect(),
            actions: lock(&self.actions)
                .iter()
                .map(|one| lock(one).clone())
                .collect(),
            ..lock(&self.task).clone()
        }
    }
}

#[implement(ITaskDefinition)]
pub struct Definition(pub Arc<State>);
#[implement(IRegistrationInfo)]
struct Information(Arc<State>);
#[implement(IPrincipal)]
struct Principal(Arc<State>);
#[implement(ITaskSettings)]
struct Settings(Arc<State>);
#[implement(IIdleSettings)]
struct IdleSettings(Arc<State>);
#[implement(IActionCollection)]
struct Actions(Arc<State>);
#[implement(IExecAction)]
struct Exec(Arc<Mutex<Action>>);

dispatch! {
    Definition_Impl => ITaskDefinition: [TASK_DEFINITION];
    Information_Impl => IRegistrationInfo: [REGISTRATION_INFO];
    Principal_Impl => IPrincipal: [PRINCIPAL];
    Settings_Impl => ITaskSettings: [TASK_SETTINGS];
    IdleSettings_Impl => IIdleSettings: [IDLE_SETTINGS];
    Actions_Impl => IActionCollection: [ACTION_COLLECTION];
    Exec_Impl => IExecAction: [ACTION EXEC_ACTION];
}

impl ITaskDefinition_Impl for Definition_Impl {
    fn RegistrationInfo(&self) -> Result<IRegistrationInfo> {
        Ok(Information(self.0.clone()).into())
    }
    fn SetRegistrationInfo(&self, information: Ref<IRegistrationInfo>) -> Result<()> {
        let other = information.ok()?.cast_object_ref::<Information>()?;
        let other = lock(&other.0.task).clone();
        let mut own = lock(&self.0.task);
        *own = Task {
            schema: own.schema,
            data: own.data.clone(),
            principal: own.principal.clone(),
            display_name: own.display_name.clone(),
            user: own.user.clone(),
            group: own.group.clone(),
            logon: own.logon.clone(),
            is_highest: own.is_highest,
            settings: own.settings.clone(),
            ..other
        };
        Ok(())
    }
    fn Triggers(&self) -> Result<ITriggerCollection> {
        Ok(triggers::Collection(self.0.clone()).into())
    }
    fn SetTriggers(&self, other: Ref<ITriggerCollection>) -> Result<()> {
        let other = other.ok()?.cast_object_ref::<triggers::Collection>()?;
        let copy = other.0.whole().triggers.into_iter();
        *lock(&self.0.triggers) = copy.map(|one| Arc::new(Mutex::new(one))).collect();
        Ok(())
    }
    fn Settings(&self) -> Result<ITaskSettings> {
        Ok(Settings(self.0.clone()).into())
    }
    fn SetSettings(&self, settings: Ref<ITaskSettings>) -> Result<()> {
        let other = settings.ok()?.cast_object_ref::<Settings>()?;
        let copy = lock(&other.0.task).settings.clone();
        lock(&self.0.task).settings = copy;
        Ok(())
    }
    fn Data(&self, target: *mut BSTR) -> Result<()> {
        put_text(target, &lock(&self.0.task).data)
    }
    fn SetData(&self, data: &BSTR) -> Result<()> {
        lock(&self.0.task).data = data.to_string();
        Ok(())
    }
    fn Principal(&self) -> Result<IPrincipal> {
        Ok(Principal(self.0.clone()).into())
    }
    fn SetPrincipal(&self, principal: Ref<IPrincipal>) -> Result<()> {
        let other = principal.ok()?.cast_object_ref::<Principal>()?;
        let other = lock(&other.0.task).clone();
        let mut own = lock(&self.0.task);
        (own.principal, own.display_name) = (other.principal, other.display_name);
        (own.user, own.group, own.logon) = (other.user, other.group, other.logon);
        own.is_highest = other.is_highest;
        Ok(())
    }
    fn Actions(&self) -> Result<IActionCollection> {
        Ok(Actions(self.0.clone()).into())
    }
    fn SetActions(&self, actions: Ref<IActionCollection>) -> Result<()> {
        let other = actions.ok()?.cast_object_ref::<Actions>()?;
        let copy = other.0.whole().actions.into_iter();
        *lock(&self.0.actions) = copy.map(|one| Arc::new(Mutex::new(one))).collect();
        Ok(())
    }
    fn XmlText(&self, target: *mut BSTR) -> Result<()> {
        put_text(target, &self.0.whole().write())
    }
    fn SetXmlText(&self, xml: &BSTR) -> Result<()> {
        self.0.set(answer(Task::parse(&xml.to_string()))?);
        Ok(())
    }
}

/// Properties of the definition that are a text.
macro_rules! texts {
    ($($get:ident $set:ident $field:ident)*) => {$(
        fn $get(&self, target: *mut BSTR) -> Result<()> {
            put_text(target, &lock(&self.0.task).$field)
        }
        fn $set(&self, text: &BSTR) -> Result<()> {
            lock(&self.0.task).$field = text.to_string();
            Ok(())
        }
    )*};
}

/// Those of the settings that are yes or no.
macro_rules! flags {
    ($($get:ident $set:ident $field:ident)*) => {$(
        fn $get(&self, target: *mut VARIANT_BOOL) -> Result<()> {
            put_flag(target, lock(&self.0.task).settings.$field)
        }
        fn $set(&self, flag: VARIANT_BOOL) -> Result<()> {
            lock(&self.0.task).settings.$field = flag.as_bool();
            Ok(())
        }
    )*};
}

/// Those of the settings that are a span of time.
macro_rules! spans {
    ($($get:ident $set:ident $field:ident)*) => {$(
        fn $get(&self, target: *mut BSTR) -> Result<()> {
            put_text(target, &write_span(lock(&self.0.task).settings.$field))
        }
        fn $set(&self, text: &BSTR) -> Result<()> {
            let usual = Values::default().$field;
            lock(&self.0.task).settings.$field = read_span(text)?.unwrap_or(usual);
            Ok(())
        }
    )*};
}

impl IRegistrationInfo_Impl for Information_Impl {
    texts! {
        Description SetDescription description
        Author SetAuthor author
        Version SetVersion version
        Date SetDate date
        Documentation SetDocumentation documentation
        URI SetURI uri
        Source SetSource source
    }
    fn XmlText(&self, _target: *mut BSTR) -> Result<()> {
        fail(E_NOTIMPL)
    }
    fn SetXmlText(&self, _text: &BSTR) -> Result<()> {
        fail(E_NOTIMPL)
    }
    fn SecurityDescriptor(&self, target: *mut VARIANT) -> Result<()> {
        let text = lock(&self.0.task).security.clone();
        let value = match text.is_empty() {
            true => VARIANT::default(),
            false => VARIANT::from(BSTR::from(text)),
        };
        put(target, value)
    }
    fn SetSecurityDescriptor(&self, descriptor: &VARIANT) -> Result<()> {
        lock(&self.0.task).security = text_of(descriptor)?;
        Ok(())
    }
}

const LOGONS: [(TASK_LOGON_TYPE, &str); 6] = [
    (TASK_LOGON_PASSWORD, "Password"),
    (TASK_LOGON_S4U, "S4U"),
    (TASK_LOGON_INTERACTIVE_TOKEN, "InteractiveToken"),
    (TASK_LOGON_GROUP, "Group"),
    (TASK_LOGON_SERVICE_ACCOUNT, "ServiceAccount"),
    (
        TASK_LOGON_INTERACTIVE_TOKEN_OR_PASSWORD,
        "InteractiveTokenOrPassword",
    ),
];

/// How it is written. Two of them are known by who it is and are not written.
pub fn logon_name(logon: TASK_LOGON_TYPE) -> Result<&'static str> {
    if [
        TASK_LOGON_NONE,
        TASK_LOGON_GROUP,
        TASK_LOGON_SERVICE_ACCOUNT,
    ]
    .contains(&logon)
    {
        return Ok("");
    }
    let found = LOGONS.iter().find(|one| one.0 == logon);
    found
        .map(|one| one.1)
        .ok_or(Error::from_hresult(E_INVALIDARG))
}

impl IPrincipal_Impl for Principal_Impl {
    texts! {
        Id SetId principal
        DisplayName SetDisplayName display_name
        UserId SetUserId user
        GroupId SetGroupId group
    }
    fn LogonType(&self, target: *mut TASK_LOGON_TYPE) -> Result<()> {
        let task = lock(&self.0.task);
        let found = LOGONS.iter().find(|one| one.1 == task.logon);
        put(
            target,
            match found {
                Some(found) => found.0,
                None if !task.group.is_empty() => TASK_LOGON_GROUP,
                None => TASK_LOGON_NONE,
            },
        )
    }
    fn SetLogonType(&self, logon: TASK_LOGON_TYPE) -> Result<()> {
        lock(&self.0.task).logon = logon_name(logon)?.into();
        Ok(())
    }
    fn RunLevel(&self, target: *mut TASK_RUNLEVEL_TYPE) -> Result<()> {
        put(
            target,
            TASK_RUNLEVEL_TYPE(lock(&self.0.task).is_highest as i32),
        )
    }
    fn SetRunLevel(&self, level: TASK_RUNLEVEL_TYPE) -> Result<()> {
        lock(&self.0.task).is_highest = match level {
            TASK_RUNLEVEL_LUA => false,
            TASK_RUNLEVEL_HIGHEST => true,
            _ => return fail(E_INVALIDARG),
        };
        Ok(())
    }
}

impl ITaskSettings_Impl for Settings_Impl {
    flags! {
        AllowDemandStart SetAllowDemandStart on_demand
        StopIfGoingOnBatteries SetStopIfGoingOnBatteries stop_on_batteries
        DisallowStartIfOnBatteries SetDisallowStartIfOnBatteries not_on_batteries
        AllowHardTerminate SetAllowHardTerminate allows_hard_terminate
        StartWhenAvailable SetStartWhenAvailable start_when_available
        RunOnlyIfNetworkAvailable SetRunOnlyIfNetworkAvailable needs_network
        Enabled SetEnabled is_enabled
        Hidden SetHidden is_hidden
        RunOnlyIfIdle SetRunOnlyIfIdle only_if_idle
        WakeToRun SetWakeToRun wakes
    }
    spans! {
        ExecutionTimeLimit SetExecutionTimeLimit limit
    }
    fn RestartInterval(&self, target: *mut BSTR) -> Result<()> {
        let interval = Some(lock(&self.0.task).settings.restart_interval).filter(|one| *one > 0);
        put_text(target, &interval.map_or(String::new(), write_span))
    }
    fn SetRestartInterval(&self, interval: &BSTR) -> Result<()> {
        lock(&self.0.task).settings.restart_interval = read_span(interval)?.unwrap_or(0);
        Ok(())
    }
    fn RestartCount(&self, target: *mut i32) -> Result<()> {
        put(target, lock(&self.0.task).settings.restart_count as i32)
    }
    fn SetRestartCount(&self, count: i32) -> Result<()> {
        lock(&self.0.task).settings.restart_count = count.max(0) as i64;
        Ok(())
    }
    fn MultipleInstances(&self, target: *mut TASK_INSTANCES_POLICY) -> Result<()> {
        let own = lock(&self.0.task).settings.instances;
        let at = INSTANCES.iter().position(|one| one.0 == own).unwrap_or(0);
        put(target, TASK_INSTANCES_POLICY(at as i32))
    }
    fn SetMultipleInstances(&self, policy: TASK_INSTANCES_POLICY) -> Result<()> {
        let found = usize::try_from(policy.0)
            .ok()
            .and_then(|at| INSTANCES.get(at));
        let found = found.ok_or(Error::from_hresult(E_INVALIDARG))?;
        lock(&self.0.task).settings.instances = found.0;
        Ok(())
    }
    fn XmlText(&self, _target: *mut BSTR) -> Result<()> {
        fail(E_NOTIMPL)
    }
    fn SetXmlText(&self, _text: &BSTR) -> Result<()> {
        fail(E_NOTIMPL)
    }
    fn DeleteExpiredTaskAfter(&self, target: *mut BSTR) -> Result<()> {
        let after = lock(&self.0.task).settings.delete_after;
        put_text(target, &after.map_or(String::new(), write_span))
    }
    fn SetDeleteExpiredTaskAfter(&self, after: &BSTR) -> Result<()> {
        lock(&self.0.task).settings.delete_after = read_span(after)?;
        Ok(())
    }
    fn Priority(&self, target: *mut i32) -> Result<()> {
        put(target, lock(&self.0.task).settings.priority as i32)
    }
    fn SetPriority(&self, priority: i32) -> Result<()> {
        if !(0..=10).contains(&priority) {
            return fail(E_INVALIDARG);
        }
        lock(&self.0.task).settings.priority = priority as i64;
        Ok(())
    }
    /// The second number of the version of the format, which starts at one.
    fn Compatibility(&self, target: *mut TASK_COMPATIBILITY) -> Result<()> {
        put(
            target,
            TASK_COMPATIBILITY(lock(&self.0.task).schema.unwrap_or(2) as i32),
        )
    }
    fn SetCompatibility(&self, level: TASK_COMPATIBILITY) -> Result<()> {
        if !(1..=6).contains(&level.0) {
            return fail(E_INVALIDARG);
        }
        lock(&self.0.task).schema = Some(level.0 as i64);
        Ok(())
    }
    fn IdleSettings(&self) -> Result<IIdleSettings> {
        Ok(IdleSettings(self.0.clone()).into())
    }
    fn SetIdleSettings(&self, other: Ref<IIdleSettings>) -> Result<()> {
        let other = other.ok()?.cast_object_ref::<IdleSettings>()?;
        let other = lock(&other.0.task).settings.clone();
        let own = &mut lock(&self.0.task).settings;
        (own.idle_duration, own.idle_wait) = (other.idle_duration, other.idle_wait);
        (own.stop_on_idle_end, own.restart_on_idle) =
            (other.stop_on_idle_end, other.restart_on_idle);
        Ok(())
    }
    /// Waiting for a network in particular.
    fn NetworkSettings(&self) -> Result<INetworkSettings> {
        Err(error(NOT_SUPPORTED))
    }
    fn SetNetworkSettings(&self, _settings: Ref<INetworkSettings>) -> Result<()> {
        Err(error(NOT_SUPPORTED))
    }
}

impl IIdleSettings_Impl for IdleSettings_Impl {
    spans! {
        IdleDuration SetIdleDuration idle_duration
        WaitTimeout SetWaitTimeout idle_wait
    }
    flags! {
        StopOnIdleEnd SetStopOnIdleEnd stop_on_idle_end
        RestartOnIdle SetRestartOnIdle restart_on_idle
    }
}

fn exec(action: &Arc<Mutex<Action>>) -> Result<IAction> {
    IExecAction::from(Exec(action.clone())).cast()
}

impl IActionCollection_Impl for Actions_Impl {
    fn Count(&self, target: *mut i32) -> Result<()> {
        put(target, lock(&self.0.actions).len() as i32)
    }
    fn get_Item(&self, index: i32) -> Result<IAction> {
        let actions = lock(&self.0.actions);
        exec(
            actions
                .get(lists::from_one(index)?)
                .ok_or(Error::from_hresult(E_INVALIDARG))?,
        )
    }
    fn _NewEnum(&self) -> Result<IUnknown> {
        let all = lock(&self.0.actions).clone();
        lists::enumerate(
            all.iter()
                .map(|one| exec(one)?.cast())
                .collect::<Result<_>>()?,
        )
    }
    fn XmlText(&self, _target: *mut BSTR) -> Result<()> {
        fail(E_NOTIMPL)
    }
    fn SetXmlText(&self, _text: &BSTR) -> Result<()> {
        fail(E_NOTIMPL)
    }
    /// Only programs: neither objects, nor mails, nor messages.
    fn Create(&self, kind: TASK_ACTION_TYPE) -> Result<IAction> {
        if kind != TASK_ACTION_EXEC {
            return Err(error(NOT_SUPPORTED));
        }
        let action = Arc::new(Mutex::new(Action::default()));
        lock(&self.0.actions).push(action.clone());
        exec(&action)
    }
    fn Remove(&self, index: &VARIANT) -> Result<()> {
        let mut actions = lock(&self.0.actions);
        let at = lists::find(index, actions.iter().map(|one| lock(one).id.clone()))?;
        actions.remove(at);
        Ok(())
    }
    fn Clear(&self) -> Result<()> {
        lock(&self.0.actions).clear();
        Ok(())
    }
    /// There is only one who it can run as.
    fn Context(&self, target: *mut BSTR) -> Result<()> {
        put_text(target, &lock(&self.0.task).principal)
    }
    fn SetContext(&self, context: &BSTR) -> Result<()> {
        lock(&self.0.task).principal = context.to_string();
        Ok(())
    }
}

/// The texts of an action.
macro_rules! own_texts {
    ($($get:ident $set:ident $field:ident)*) => {$(
        fn $get(&self, target: *mut BSTR) -> Result<()> {
            put_text(target, &lock(&self.0).$field)
        }
        fn $set(&self, text: &BSTR) -> Result<()> {
            lock(&self.0).$field = text.to_string();
            Ok(())
        }
    )*};
}

impl IAction_Impl for Exec_Impl {
    own_texts!(Id SetId id);
    fn Type(&self, target: *mut TASK_ACTION_TYPE) -> Result<()> {
        put(target, TASK_ACTION_EXEC)
    }
}

impl IExecAction_Impl for Exec_Impl {
    own_texts! {
        Path SetPath program
        Arguments SetArguments arguments
        WorkingDirectory SetWorkingDirectory folder
    }
}
