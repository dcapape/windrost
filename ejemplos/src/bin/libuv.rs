//! What `libuv`, and with it Node and Bun, asks the system for to look at files and to wait for
//! sockets. It must give the same on Windows and on mi-os.

use std::io::Write;
use std::mem::{offset_of, size_of, zeroed};
use std::net::{TcpListener, TcpStream};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, AsRawSocket};

type Handle = usize;

const PENDING: u32 = 0x103;
const CANCELLED: u32 = 0xC000_0120;
const BUFFER_OVERFLOW: u32 = 0x8000_0005;
const RECEIVE: u32 = 0x1;
const SEND: u32 = 0x4;
const SOL_SOCKET: i32 = 0xFFFF;
const SO_PROTOCOL_INFOW: i32 = 0x2005;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct IoStatus {
    status: usize,
    information: usize,
}

/// `FILE_ALL_INFORMATION`.
#[repr(C)]
struct AllInformation {
    times: [i64; 4],
    attributes: u32,
    allocation: i64,
    size: i64,
    links: u32,
    delete_pending: u8,
    directory: u8,
    number: u64,
    extended: u32,
    access: u32,
    position: u64,
    mode: u32,
    alignment: u32,
    name_length: u32,
    name: [u16; 2],
}

/// `FILE_FS_VOLUME_INFORMATION`.
#[repr(C)]
struct VolumeInformation {
    created: i64,
    serial: u32,
    label_length: u32,
    supports_objects: u8,
    label: [u16; 1],
}

/// `AFD_POLL_INFO` with a single socket.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PollInfo {
    timeout: i64,
    count: u32,
    exclusive: u32,
    socket: Handle,
    events: u32,
    status: u32,
}

#[derive(Clone, Copy, Default)]
struct Poll {
    io: IoStatus,
    info: PollInfo,
}

#[repr(C)]
#[derive(Default)]
struct Entry {
    key: usize,
    context: usize,
    internal: usize,
    transferred: u32,
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryInformationFile(
        file: Handle,
        io: *mut IoStatus,
        data: *mut AllInformation,
        size: u32,
        class: u32,
    ) -> u32;
    fn NtQueryVolumeInformationFile(
        file: Handle,
        io: *mut IoStatus,
        data: *mut VolumeInformation,
        size: u32,
        class: u32,
    ) -> u32;
    fn NtDeviceIoControlFile(
        file: Handle,
        event: Handle,
        routine: usize,
        context: usize,
        io: *mut IoStatus,
        code: u32,
        input: *const PollInfo,
        input_size: u32,
        output: *mut PollInfo,
        output_size: u32,
    ) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateIoCompletionPort(file: Handle, port: Handle, key: usize, threads: u32) -> Handle;
    fn GetQueuedCompletionStatusEx(
        port: Handle,
        entries: *mut Entry,
        capacity: u32,
        count: *mut u32,
        ms: u32,
        alertable: i32,
    ) -> i32;
}

#[link(name = "ws2_32")]
unsafe extern "system" {
    fn getsockopt(socket: Handle, level: i32, name: i32, value: *mut u8, size: *mut i32) -> i32;
    fn WSASocketW(
        family: i32,
        kind: i32,
        protocol: i32,
        information: *const u8,
        group: u32,
        flags: u32,
    ) -> Handle;
    fn recv(socket: Handle, data: *mut u8, size: i32, flags: i32) -> i32;
    fn closesocket(socket: Handle) -> i32;
}

fn files() {
    let path = std::env::temp_dir().join("libuv-prueba.txt");
    std::fs::write(&path, "doce letras.").unwrap();
    let read_attributes = 0x80;
    let file = std::fs::OpenOptions::new()
        .access_mode(read_attributes)
        .open(&path)
        .unwrap();
    let handle = file.as_raw_handle() as Handle;
    // SAFETY: the pointers are valid during the calls, and all zeros is a valid value.
    unsafe {
        let (mut all, mut io) = (zeroed::<AllInformation>(), IoStatus::default());
        let size = size_of::<AllInformation>() as u32;
        let status = NtQueryInformationFile(handle, &mut io, &mut all, size, 18);
        // The path does not fit, and says how long it is.
        println!(
            "todo: {}, {} bytes, {} enlace, carpeta {}, numerado {}, nombre {}, empieza bien {}",
            status == BUFFER_OVERFLOW,
            all.size,
            all.links,
            all.directory,
            all.number != 0,
            all.name_length > 4,
            all.name[0] == b'\\' as u16,
        );
        let too_small = offset_of!(AllInformation, name_length) as u32;
        let status = NtQueryInformationFile(handle, &mut io, &mut all, too_small, 18);
        println!("sin sitio: {status:#x}");

        let mut volume = zeroed::<VolumeInformation>();
        let size = size_of::<VolumeInformation>() as u32;
        let status = NtQueryVolumeInformationFile(handle, &mut io, &mut volume, size, 1);
        let known = status == 0 || status == BUFFER_OVERFLOW;
        println!("volumen: {known}, {}", volume.serial != 0);
    }
    drop(file);
    std::fs::remove_file(path).unwrap();
}

/// Asks `peer` to wait for `socket`, instead of whatever it was waiting for.
fn start(peer: Handle, socket: Handle, events: u32, poll: *mut Poll) -> bool {
    const IOCTL_AFD_POLL: u32 = 0x12024;
    let size = size_of::<PollInfo>() as u32;
    // SAFETY: the waits last until the end of the program.
    let status = unsafe {
        (*poll).io.status = PENDING as usize;
        (*poll).info = PollInfo {
            timeout: i64::MAX,
            count: 1,
            exclusive: 1,
            socket,
            events,
            status: 0,
        };
        let (io, info) = (&raw mut (*poll).io, &raw mut (*poll).info);
        let context = poll as usize;
        NtDeviceIoControlFile(
            peer,
            0,
            0,
            context,
            io,
            IOCTL_AFD_POLL,
            info,
            size,
            info,
            size,
        )
    };
    status == 0 || status == PENDING
}

fn sockets() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let ours = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (mut theirs, _) = listener.accept().unwrap();
    let socket = ours.as_raw_socket() as Handle;
    // SAFETY: the pointers are valid during the calls, and those of the waits always are.
    unsafe {
        let (mut described, mut size) = ([0; 628], 628);
        let got = getsockopt(
            socket,
            SOL_SOCKET,
            SO_PROTOCOL_INFOW,
            described.as_mut_ptr(),
            &mut size,
        );
        const FROM_INFORMATION: i32 = -1;
        const OVERLAPPED: u32 = 1;
        let any = FROM_INFORMATION;
        let peer = WSASocketW(any, any, any, described.as_ptr(), 0, OVERLAPPED);
        println!("descrito: {}, otro igual: {}", got == 0, peer != usize::MAX);

        let port = CreateIoCompletionPort(peer, 0, peer, 0);
        let polls: *mut Poll = Box::leak(Box::new([Poll::default(); 2])).as_mut_ptr();
        let next = |ms| {
            let (mut entry, mut count) = (Entry::default(), 0);
            if GetQueuedCompletionStatusEx(port, &mut entry, 1, &mut count, ms, 0) == 0 {
                return "nada".to_owned();
            }
            let which = (entry.context - polls as usize) / size_of::<Poll>();
            let poll = polls.add(which).read_volatile();
            match poll.io.status as u32 {
                0 => format!("{which}: {:#x}", poll.info.events),
                CANCELLED => format!("{which}: cancelada"),
                other => format!("{which}: {other:#x}"),
            }
        };
        println!("espera leer: {}", start(peer, socket, RECEIVE, polls));
        println!("  {}", next(50));
        // It takes the place of the other one.
        let both = start(peer, socket, RECEIVE | SEND, polls.add(1));
        let mut seen = [next(5000), next(5000)];
        seen.sort();
        println!("también escribir: {both}, {seen:?}");
        println!("otra vez leer: {}", start(peer, socket, RECEIVE, polls));
        theirs.write_all(b"hola").unwrap();
        println!("  {}", next(5000));

        const PUSH_IMMEDIATE: i32 = 0x20;
        let mut data = [0; 16];
        let count = recv(socket, data.as_mut_ptr(), 16, PUSH_IMMEDIATE);
        println!(
            "leído: {:?}",
            str::from_utf8(&data[..count.max(0) as usize])
        );
        closesocket(peer);
    }
}

fn main() {
    files();
    sockets();
}
