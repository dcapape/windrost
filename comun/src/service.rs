//! What the programs and `services.exe` say to each other about services and scheduled tasks. The
//! numbers of services are those of `winsvc.h`.

/// What is asked for. Each request starts with one of these.
pub mod operation {
    pub const LIST: u64 = 1;
    pub const OPEN: u64 = 2;
    pub const CREATE: u64 = 3;
    pub const DELETE: u64 = 4;
    pub const START: u64 = 5;
    pub const CONTROL: u64 = 6;
    pub const STATUS: u64 = 7;
    pub const CONFIGURATION: u64 = 8;
    pub const CHANGE: u64 = 9;
    pub const MORE: u64 = 10;
    pub const CHANGE_MORE: u64 = 11;
    pub const DEPENDENTS: u64 = 12;
    pub const DISPLAY_NAME: u64 = 13;
    pub const KEY_NAME: u64 = 14;
    /// Who can use one: which parts are asked for, or given, and the descriptor.
    pub const SECURITY: u64 = 15;
    pub const SET_SECURITY: u64 = 16;
    /// Only for the programs of the services: how the last order has gone, and what is next.
    pub const NEXT: u64 = 20;
    pub const REPORT: u64 = 21;

    // Those of tasks.
    pub const TASKS: u64 = 40;
    pub const TASK: u64 = 41;
    pub const REGISTER_TASK: u64 = 42;
    pub const DELETE_TASK: u64 = 43;
    pub const RUN_TASK: u64 = 44;
    pub const END_TASK: u64 = 45;
    pub const ENABLE_TASK: u64 = 46;
    pub const TASK_FOLDERS: u64 = 47;
    pub const CREATE_TASK_FOLDER: u64 = 48;
    pub const DELETE_TASK_FOLDER: u64 = 49;
    pub const RUNNING_TASKS: u64 = 50;
    pub const TASK_SECURITY: u64 = 51;
    pub const SET_TASK_SECURITY: u64 = 52;

    // Those of the event log.
    pub const CHANNELS: u64 = 70;
    pub const CHANNEL: u64 = 71;
    pub const CHANGE_CHANNEL: u64 = 72;
    pub const CLEAR_EVENTS: u64 = 73;
    pub const READ_EVENTS: u64 = 74;
    pub const WRITE_EVENT: u64 = 75;
    pub const WAIT_EVENTS: u64 = 76;
    /// What is noted: nothing, or what it has to be for each one of `audit`.
    pub const AUDIT_POLICY: u64 = 77;
    pub const SET_AUDIT_POLICY: u64 = 78;

    // Those of the session.
    /// Whether it is also disconnected follows.
    pub const LOCK_SESSION: u64 = 80;
    /// A window that wants to know what happens with it, and whether it still does.
    pub const SESSION_WINDOW: u64 = 81;
    /// Two numbers: whether it is locked and whether it is disconnected.
    pub const SESSION_STATE: u64 = 82;
    /// Whether someone has just signed in, or has left. Only `winlogon.exe` says it.
    pub const SESSION_OWNER: u64 = 83;
}

/// What the program of a service has to do.
pub mod order {
    pub const START: u64 = 1;
    pub const CONTROL: u64 = 2;
    pub const END: u64 = 3;
}

pub mod right {
    pub const CONNECT: u32 = 1;
    pub const CREATE: u32 = 2;
    pub const ENUMERATE: u32 = 4;
    pub const LOCK: u32 = 8;
    /// What reading, writing, executing and everything mean for the manager.
    pub const MANAGER: [u32; 4] = [0x2_0014, 0x2_0022, 0x2_0009, 0xF_003F];
    /// What those that are not administrators can have.
    pub const MANAGER_LOWER: u32 = 0x2_0015;

    pub const QUERY_CONFIG: u32 = 1;
    pub const CHANGE_CONFIG: u32 = 2;
    pub const QUERY_STATUS: u32 = 4;
    pub const ENUMERATE_DEPENDENTS: u32 = 8;
    pub const START: u32 = 0x10;
    pub const STOP: u32 = 0x20;
    pub const PAUSE: u32 = 0x40;
    pub const INTERROGATE: u32 = 0x80;
    pub const USER_CONTROL: u32 = 0x100;
    pub const DELETE: u32 = 0x1_0000;
    pub const READ_CONTROL: u32 = 0x2_0000;
    pub const WRITE_DAC: u32 = 0x4_0000;
    pub const WRITE_OWNER: u32 = 0x8_0000;
    pub const SERVICE: [u32; 4] = [0x2_008D, 0x2_0002, 0x2_0170, 0xF_01FF];
    /// What the services and whoever is using the computer can do, if nobody has changed it.
    pub const SERVICE_LOWER: u32 = 0x2_018D;
    /// Only the handle that a service says how it is with has it.
    pub const REPORT: u32 = 1 << 30;

    /// What sending an order needs, or `None` if nobody can.
    pub fn of_order(code: u32) -> Option<u32> {
        Some(match code {
            super::STOP => STOP,
            super::PAUSE | super::CONTINUE | 6..=10 => PAUSE,
            super::INTERROGATE => INTERROGATE,
            128..=255 => USER_CONTROL,
            _ => return None,
        })
    }

    /// The rights, with the generic ones as those that they stand for.
    pub fn map(rights: u32, meanings: [u32; 4]) -> u32 {
        const GENERIC: [u32; 4] = [0x8000_0000, 0x4000_0000, 0x2000_0000, 0x1000_0000];
        let mut mapped = rights & 0x0FFF_FFFF;
        for (flag, meaning) in GENERIC.into_iter().zip(meanings) {
            if rights & flag != 0 {
                mapped |= meaning;
            }
        }
        mapped
    }
}

pub const NO_CHANGE: u32 = u32::MAX;

// The orders.
pub const STOP: u32 = 1;
pub const PAUSE: u32 = 2;
pub const CONTINUE: u32 = 3;
pub const INTERROGATE: u32 = 4;
pub const SHUTDOWN: u32 = 5;
pub const SESSION_CHANGE: u32 = 14;
pub const PRESHUTDOWN: u32 = 15;

/// What a service accepts.
pub mod accepts {
    pub const STOP: u32 = 1;
    pub const PAUSE: u32 = 2;
    pub const SHUTDOWN: u32 = 4;
    pub const PARAMETERS: u32 = 8;
    pub const NETWORK: u32 = 0x10;
    pub const SESSION: u32 = 0x80;
    pub const PRESHUTDOWN: u32 = 0x100;
}

pub mod state {
    pub const STOPPED: u32 = 1;
    pub const STARTING: u32 = 2;
    pub const STOPPING: u32 = 3;
    pub const RUNNING: u32 = 4;
    pub const CONTINUING: u32 = 5;
    pub const PAUSING: u32 = 6;
    pub const PAUSED: u32 = 7;
}

/// How it is started.
pub mod start {
    pub const BOOT: u32 = 0;
    pub const SYSTEM: u32 = 1;
    pub const AUTOMATIC: u32 = 2;
    pub const DEMAND: u32 = 3;
    pub const DISABLED: u32 = 4;
}

/// Its type.
pub mod kind {
    pub const KERNEL: u32 = 1;
    pub const FILE_SYSTEM: u32 = 2;
    pub const OWN: u32 = 0x10;
    pub const SHARED: u32 = 0x20;
    pub const INTERACTIVE: u32 = 0x100;
}

// What `ChangeServiceConfig2` changes.
pub const DESCRIPTION: u32 = 1;
pub const FAILURE_ACTIONS: u32 = 2;
pub const DELAYED: u32 = 3;
pub const FAILURE_FLAG: u32 = 4;
pub const OWN_SID: u32 = 5;
pub const PRIVILEGES: u32 = 6;
pub const LAST_TIMEOUT: u32 = 7;
/// The most actions that a list has here.
pub const MOST_ACTIONS: u32 = 64;
