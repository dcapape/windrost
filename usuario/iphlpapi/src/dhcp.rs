//! `dhcpcsvc` and `dhcpcsvc6`: asking the DHCP server for more things than the address. The kernel
//! only asks it for what the network needs, and does not keep the rest of its answer.

const SUCCESS: u32 = 0;
const FILE_NOT_FOUND: u32 = 2;
const NOT_SUPPORTED: u32 = 50;
const VERSION: u32 = 2;

macro_rules! start {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(version: *mut u32) -> u32 {
            if !version.is_null() {
                // SAFETY: the caller guarantees it.
                unsafe { *version = VERSION };
            }
            SUCCESS
        }
    )* };
}

start! { DhcpCApiInitialize Dhcpv6CApiInitialize }

macro_rules! answers {
    ($($answer:expr => { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u32 {
            $answer
        }
    )*)* };
}

answers! {
    SUCCESS => { DhcpCApiCleanup Dhcpv6CApiCleanup }
    // The server has not given them.
    FILE_NOT_FOUND => { DhcpRequestParams Dhcpv6RequestParams }
    NOT_SUPPORTED => {
        DhcpUndoRequestParams DhcpRegisterParamChange DhcpDeRegisterParamChange
        DhcpRemoveDNSRegistrations Dhcpv6RequestPrefix Dhcpv6RenewPrefix Dhcpv6ReleasePrefix
    }
}
