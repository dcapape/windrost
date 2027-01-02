//! `rpcss.dll`: the service `RpcEptMapper`, which `svchost.exe` runs.

mod mapper;
mod server;
mod service;

use service::Service;

/// Knows where each interface is attended.
///
/// # Safety
///
/// The arguments have to be those of a service.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcEptMapperMain(_count: u32, arguments: *const *const u16) {
    // SAFETY: the first one is always the name.
    let service = Service::new(unsafe { *arguments });
    service.started(mapper::start());
}
