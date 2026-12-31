//! `regserver`: changes what belongs to the user in the registry for the programs that do not have the
//! rights of an administrator. The kernel opens it, above all the other programs, the first time
//! that one of them needs it. What it does is in `kernel32.dll`.

#![windows_subsystem = "windows"]

use ordenes::line::function;
use std::ffi::c_void;

fn main() {
    type Run = unsafe extern "system" fn();
    // If someone else opens it, it cannot listen, and it ends.
    if let Some(run) = function(c"kernel32.dll", c"MiosServeRegistry") {
        // SAFETY: it is the signature of that function.
        unsafe { std::mem::transmute::<*const c_void, Run>(run)() };
    }
}
