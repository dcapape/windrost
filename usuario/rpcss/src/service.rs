//! What a service says of itself. These ones, as in Windows, cannot be stopped: everything that
//! uses them would be left waiting.

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegisterServiceCtrlHandlerExW(
        name: *const u16,
        handler: unsafe extern "system" fn(u32, u32, usize, usize) -> u32,
        context: usize,
    ) -> u64;
    fn SetServiceStatus(handle: u64, status: *const [u32; 7]) -> i32;
}

pub struct Service(u64);

unsafe extern "system" fn handle(code: u32, _: u32, _: usize, _: usize) -> u32 {
    const INTERROGATE: u32 = 4;
    const NOT_IMPLEMENTED: u32 = 120;
    match code {
        INTERROGATE => 0,
        _ => NOT_IMPLEMENTED,
    }
}

impl Service {
    pub fn new(name: *const u16) -> Self {
        // SAFETY: the name is that of the service, which ends in a null.
        let new = Self(unsafe { RegisterServiceCtrlHandlerExW(name, handle, 0) });
        const STARTING: u32 = 2;
        new.tell(STARTING, 0);
        new
    }

    /// It runs, or there has been an error.
    pub fn started(&self, error: u32) {
        const STOPPED: u32 = 1;
        const RUNNING: u32 = 4;
        self.tell(if error == 0 { RUNNING } else { STOPPED }, error);
    }

    fn tell(&self, state: u32, error: u32) {
        const SHARED: u32 = 0x20;
        const PATIENCE: u32 = 10_000;
        let hint = if state == 2 { PATIENCE } else { 0 };
        // SAFETY: the pointer is valid during the call.
        unsafe { SetServiceStatus(self.0, &[SHARED, state, 0, error, 0, 0, hint]) };
    }
}
