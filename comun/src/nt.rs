//! Constantes y estructuras de la API nativa de Windows, según la documentación
//! pública de Microsoft (Windows SDK, `winternl.h`).

use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6};

/// Números de las llamadas al sistema. En Windows cambian de una versión a otra
/// y solo los conoce `ntdll`, así que estos son propios de mi-os.
pub mod syscall {
    pub const TERMINATE_PROCESS: u32 = 0;
    pub const DISPLAY_STRING: u32 = 1;
    pub const WRITE_FILE: u32 = 2;
    pub const READ_FILE: u32 = 3;
    pub const CLOSE: u32 = 4;
    pub const ALLOCATE_VIRTUAL_MEMORY: u32 = 5;
    pub const FREE_VIRTUAL_MEMORY: u32 = 6;
    pub const PROTECT_VIRTUAL_MEMORY: u32 = 7;
    pub const CREATE_FILE: u32 = 8;
    pub const QUERY_INFORMATION_FILE: u32 = 9;
    pub const SET_INFORMATION_FILE: u32 = 10;
    pub const QUERY_DIRECTORY_FILE: u32 = 11;
    pub const CREATE_SECTION: u32 = 12;
    pub const MAP_VIEW_OF_SECTION: u32 = 13;
    pub const UNMAP_VIEW_OF_SECTION: u32 = 14;
    pub const DELAY_EXECUTION: u32 = 15;
    pub const YIELD_EXECUTION: u32 = 16;
    pub const QUERY_SYSTEM_TIME: u32 = 17;
    pub const QUERY_PERFORMANCE_COUNTER: u32 = 18;
    pub const QUERY_VOLUME_INFORMATION_FILE: u32 = 19;
    pub const CREATE_THREAD: u32 = 20;
    pub const TERMINATE_THREAD: u32 = 21;
    pub const RESUME_THREAD: u32 = 22;
    pub const QUERY_INFORMATION_THREAD: u32 = 23;
    pub const QUERY_INFORMATION_PROCESS: u32 = 24;
    pub const WAIT_FOR_SINGLE_OBJECT: u32 = 25;
    pub const WAIT_FOR_MULTIPLE_OBJECTS: u32 = 26;
    pub const CREATE_EVENT: u32 = 27;
    pub const SET_EVENT: u32 = 28;
    pub const RESET_EVENT: u32 = 29;
    pub const CREATE_MUTANT: u32 = 30;
    pub const RELEASE_MUTANT: u32 = 31;
    pub const CREATE_SEMAPHORE: u32 = 32;
    pub const RELEASE_SEMAPHORE: u32 = 33;
    pub const DUPLICATE_OBJECT: u32 = 34;
    pub const QUERY_VIRTUAL_MEMORY: u32 = 35;
    pub const WAIT_ON_ADDRESS: u32 = 36;
    pub const WAKE_BY_ADDRESS: u32 = 37;
    pub const CONTINUE: u32 = 38;
    pub const RAISE_EXCEPTION: u32 = 39;
    pub const CREATE_USER_PROCESS: u32 = 40;
    pub const CONSOLE_CONTROL: u32 = 41;
    pub const SET_INFORMATION_OBJECT: u32 = 42;
    pub const OPEN_OBJECT: u32 = 43;
    pub const CREATE_PIPE: u32 = 44;
    pub const FS_CONTROL_FILE: u32 = 45;
    pub const CREATE_NAMED_PIPE: u32 = 46;
    pub const CANCEL_IO: u32 = 47;
    pub const QUEUE_APC: u32 = 48;
    pub const TAKE_APC: u32 = 49;
    pub const CREATE_IO_COMPLETION: u32 = 50;
    pub const SET_IO_COMPLETION: u32 = 51;
    pub const REMOVE_IO_COMPLETION: u32 = 52;
    pub const RESUME_PROCESS: u32 = 53;
    pub const DEVICE_IO_CONTROL: u32 = 54;
    pub const SHUTDOWN_SYSTEM: u32 = 55;
    pub const QUERY_SYSTEM_INFORMATION: u32 = 56;
    pub const OPEN_PROCESS: u32 = 57;
    pub const READ_VIRTUAL_MEMORY: u32 = 58;
    pub const FLUSH_BUFFERS_FILE: u32 = 59;

    // Red. En Windows son órdenes al controlador `afd`.
    pub const NETWORK_INFORMATION: u32 = 60;
    pub const CREATE_SOCKET: u32 = 61;
    pub const BIND_SOCKET: u32 = 62;
    pub const CONNECT_SOCKET: u32 = 63;
    pub const SEND_SOCKET: u32 = 64;
    pub const RECEIVE_SOCKET: u32 = 65;
    pub const FINISH_SOCKET: u32 = 66;
    pub const QUERY_SOCKET: u32 = 67;

    pub const SET_INFORMATION_THREAD: u32 = 68;
    pub const SET_INFORMATION_PROCESS: u32 = 69;
    pub const OPEN_THREAD: u32 = 71;
    pub const SUSPEND_THREAD: u32 = 72;
    pub const SUSPEND_PROCESS: u32 = 73;
    pub const GET_CONTEXT_THREAD: u32 = 74;
    pub const CREATE_TIMER: u32 = 75;
    pub const SET_TIMER: u32 = 76;
    pub const CANCEL_TIMER: u32 = 77;
    pub const WRITE_VIRTUAL_MEMORY: u32 = 78;
    pub const NOTIFY_CHANGE_DIRECTORY_FILE: u32 = 79;
    pub const LISTEN_SOCKET: u32 = 80;
    pub const ACCEPT_SOCKET: u32 = 81;
    pub const START_SOCKET: u32 = 82;
    pub const CANCEL_THREAD_IO: u32 = 83;
    pub const SET_SOCKET: u32 = 84;

    // Trabajos.
    pub const CREATE_JOB_OBJECT: u32 = 85;
    pub const ASSIGN_PROCESS_TO_JOB_OBJECT: u32 = 86;
    pub const SET_INFORMATION_JOB_OBJECT: u32 = 87;
    pub const QUERY_INFORMATION_JOB_OBJECT: u32 = 88;
    pub const TERMINATE_JOB_OBJECT: u32 = 89;
    pub const IS_PROCESS_IN_JOB: u32 = 90;

    pub const FLUSH_VIRTUAL_MEMORY: u32 = 91;

    // Ventanas.
    pub const WINDOW_CONTROL: u32 = 70;
}

/// Código `NTSTATUS`.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Status(pub u32);

impl Status {
    pub const SUCCESS: Self = Self(0);
    /// Una espera ha terminado para atender llamadas pendientes del hilo.
    pub const USER_APC: Self = Self(0xC0);
    pub const TIMEOUT: Self = Self(0x102);
    pub const PENDING: Self = Self(0x103);
    /// Se ha cerrado la carpeta que se miraba.
    pub const NOTIFY_CLEANUP: Self = Self(0x10B);
    /// Ha cambiado algo, pero no se sabe qué: hay que mirar la carpeta entera.
    pub const NOTIFY_ENUM_DIR: Self = Self(0x10C);
    pub const OBJECT_NAME_EXISTS: Self = Self(0x4000_0000);
    pub const IMAGE_NOT_AT_BASE: Self = Self(0x4000_0003);
    pub const DATATYPE_MISALIGNMENT: Self = Self(0x8000_0002);
    pub const BREAKPOINT: Self = Self(0x8000_0003);
    pub const SINGLE_STEP: Self = Self(0x8000_0004);
    /// Había más datos de los que cabían.
    pub const BUFFER_OVERFLOW: Self = Self(0x8000_0005);
    pub const NO_MORE_FILES: Self = Self(0x8000_0006);
    pub const UNSUCCESSFUL: Self = Self(0xC000_0001);
    pub const NOT_IMPLEMENTED: Self = Self(0xC000_0002);
    pub const INVALID_INFO_CLASS: Self = Self(0xC000_0003);
    pub const INFO_LENGTH_MISMATCH: Self = Self(0xC000_0004);
    pub const ACCESS_VIOLATION: Self = Self(0xC000_0005);
    pub const INVALID_HANDLE: Self = Self(0xC000_0008);
    pub const PARTIAL_COPY: Self = Self(0x8000_000D);
    pub const INVALID_CID: Self = Self(0xC000_000B);
    pub const INVALID_PARAMETER: Self = Self(0xC000_000D);
    pub const NO_SUCH_FILE: Self = Self(0xC000_000F);
    pub const END_OF_FILE: Self = Self(0xC000_0011);
    pub const NO_MEMORY: Self = Self(0xC000_0017);
    pub const NOT_MAPPED_VIEW: Self = Self(0xC000_0019);
    /// No se puede ver un trozo así de una sección.
    pub const INVALID_VIEW_SIZE: Self = Self(0xC000_001F);
    pub const SECTION_TOO_BIG: Self = Self(0xC000_0040);
    /// La sección no admite esos permisos.
    pub const SECTION_PROTECTION: Self = Self(0xC000_004E);
    pub const MAPPED_FILE_SIZE_ZERO: Self = Self(0xC000_011E);
    pub const MAPPED_ALIGNMENT: Self = Self(0xC000_0220);
    /// Hay un programa que lo tiene en su memoria.
    pub const USER_MAPPED_FILE: Self = Self(0xC000_0243);
    pub const IN_PAGE_ERROR: Self = Self(0xC000_0006);
    pub const CONFLICTING_ADDRESSES: Self = Self(0xC000_0018);
    pub const INVALID_SYSTEM_SERVICE: Self = Self(0xC000_001C);
    pub const INVALID_DEVICE_REQUEST: Self = Self(0xC000_0010);
    pub const ILLEGAL_INSTRUCTION: Self = Self(0xC000_001D);
    pub const ACCESS_DENIED: Self = Self(0xC000_0022);
    pub const QUOTA_EXCEEDED: Self = Self(0xC000_0044);
    pub const COMMITMENT_LIMIT: Self = Self(0xC000_012D);
    pub const PROCESS_NOT_IN_JOB: Self = Self(0x0000_0123);
    pub const PROCESS_IN_JOB: Self = Self(0x0000_0124);
    pub const OBJECT_TYPE_MISMATCH: Self = Self(0xC000_0024);
    pub const NOT_COMMITTED: Self = Self(0xC000_002D);
    pub const OBJECT_NAME_INVALID: Self = Self(0xC000_0033);
    pub const OBJECT_NAME_NOT_FOUND: Self = Self(0xC000_0034);
    pub const OBJECT_NAME_COLLISION: Self = Self(0xC000_0035);
    pub const OBJECT_PATH_NOT_FOUND: Self = Self(0xC000_003A);
    pub const SHARING_VIOLATION: Self = Self(0xC000_0043);
    pub const INVALID_PAGE_PROTECTION: Self = Self(0xC000_0045);
    pub const DELETE_PENDING: Self = Self(0xC000_0056);
    pub const MUTANT_NOT_OWNED: Self = Self(0xC000_0046);
    pub const PROCESS_IS_TERMINATING: Self = Self(0xC000_010A);
    pub const SEMAPHORE_LIMIT_EXCEEDED: Self = Self(0xC000_0047);
    pub const SUSPEND_COUNT_EXCEEDED: Self = Self(0xC000_004A);
    pub const THREAD_IS_TERMINATING: Self = Self(0xC000_004B);
    pub const INVALID_IMAGE_FORMAT: Self = Self(0xC000_007B);
    pub const DISK_FULL: Self = Self(0xC000_007F);
    pub const ARRAY_BOUNDS_EXCEEDED: Self = Self(0xC000_008C);
    pub const FLOAT_INVALID_OPERATION: Self = Self(0xC000_0090);
    pub const INTEGER_DIVIDE_BY_ZERO: Self = Self(0xC000_0094);
    pub const INTEGER_OVERFLOW: Self = Self(0xC000_0095);
    pub const PRIVILEGED_INSTRUCTION: Self = Self(0xC000_0096);
    pub const FILE_IS_A_DIRECTORY: Self = Self(0xC000_00BA);
    pub const NOT_SUPPORTED: Self = Self(0xC000_00BB);
    pub const INSTANCE_NOT_AVAILABLE: Self = Self(0xC000_00AB);
    pub const PIPE_NOT_AVAILABLE: Self = Self(0xC000_00AC);
    pub const INVALID_PIPE_STATE: Self = Self(0xC000_00AD);
    pub const PIPE_BUSY: Self = Self(0xC000_00AE);
    pub const ILLEGAL_FUNCTION: Self = Self(0xC000_00AF);
    pub const PIPE_DISCONNECTED: Self = Self(0xC000_00B0);
    pub const PIPE_CLOSING: Self = Self(0xC000_00B1);
    pub const PIPE_CONNECTED: Self = Self(0xC000_00B2);
    pub const PIPE_LISTENING: Self = Self(0xC000_00B3);
    pub const INVALID_READ_MODE: Self = Self(0xC000_00B4);
    pub const PIPE_EMPTY: Self = Self(0xC000_00D9);
    pub const NOT_FOUND: Self = Self(0xC000_0225);
    pub const CANCELLED: Self = Self(0xC000_0120);
    pub const PIPE_BROKEN: Self = Self(0xC000_014B);
    pub const CONTROL_C_EXIT: Self = Self(0xC000_013A);
    pub const STACK_OVERFLOW: Self = Self(0xC000_00FD);
    pub const DIRECTORY_NOT_EMPTY: Self = Self(0xC000_0101);
    pub const NOT_A_REPARSE_POINT: Self = Self(0xC000_0275);
    pub const REPARSE_DATA_INVALID: Self = Self(0xC000_0278);
    pub const REPARSE_POINT_NOT_RESOLVED: Self = Self(0xC000_0280);
    pub const FILE_CORRUPT: Self = Self(0xC000_0102);
    pub const NOT_A_DIRECTORY: Self = Self(0xC000_0103);
    pub const CANNOT_DELETE: Self = Self(0xC000_0121);
    pub const DLL_NOT_FOUND: Self = Self(0xC000_0135);
    pub const ENTRYPOINT_NOT_FOUND: Self = Self(0xC000_0139);
    pub const DLL_INIT_FAILED: Self = Self(0xC000_0142);
    pub const IO_DEVICE_ERROR: Self = Self(0xC000_0185);
    pub const IO_TIMEOUT: Self = Self(0xC000_00B5);
    pub const INVALID_BUFFER_SIZE: Self = Self(0xC000_0206);
    pub const INVALID_ADDRESS_COMPONENT: Self = Self(0xC000_0207);
    pub const ADDRESS_ALREADY_EXISTS: Self = Self(0xC000_020A);
    pub const CONNECTION_DISCONNECTED: Self = Self(0xC000_020C);
    pub const CONNECTION_RESET: Self = Self(0xC000_020D);
    pub const CONNECTION_REFUSED: Self = Self(0xC000_0236);
    pub const CONNECTION_INVALID: Self = Self(0xC000_023A);
    pub const CONNECTION_ACTIVE: Self = Self(0xC000_023B);
    pub const NETWORK_UNREACHABLE: Self = Self(0xC000_023C);
    pub const PORT_UNREACHABLE: Self = Self(0xC000_023F);
    pub const CONNECTION_ABORTED: Self = Self(0xC000_0241);
    pub const STACK_BUFFER_OVERRUN: Self = Self(0xC000_0409);
    pub const HOPLIMIT_EXCEEDED: Self = Self(0xC000_A012);

    /// Éxito o información; los avisos y errores tienen el bit alto a uno.
    pub fn is_success(self) -> bool {
        (self.0 as i32) >= 0
    }

    /// Un error de verdad: con un aviso, la operación se ha hecho.
    pub fn is_failure(self) -> bool {
        self.0 >> 30 == 3
    }

    pub fn ok(self) -> Result<Self, Self> {
        if self.is_success() {
            Ok(self)
        } else {
            Err(self)
        }
    }
}

/// Lo que se le pide a `NtShutdownSystem`.
pub mod power {
    /// Dejarlo todo listo para apagar. mi-os también apaga.
    pub const STOP: u32 = 0;
    pub const REBOOT: u32 = 1;
    pub const OFF: u32 = 2;
}

/// Tipos de objeto con nombre, para `OPEN_OBJECT`.
pub mod object {
    pub const EVENT: u32 = 0;
    pub const MUTANT: u32 = 1;
    pub const SEMAPHORE: u32 = 2;
    pub const TIMER: u32 = 3;
    pub const JOB: u32 = 4;
    pub const SECTION: u32 = 5;
    /// Atributo de `ObjectAttributes`: lo reciben los procesos hijos.
    pub const INHERIT: u32 = 2;
}

/// Trabajos: grupos de procesos con límites comunes.
pub mod job {
    use super::IoCounters;

    // Clases de información.
    pub const ACCOUNTING: u32 = 1;
    pub const BASIC_LIMITS: u32 = 2;
    pub const PROCESSES: u32 = 3;
    pub const INTERFACE: u32 = 4;
    pub const END_OF_TIME: u32 = 6;
    pub const PORT: u32 = 7;
    pub const ACCOUNTING_AND_IO: u32 = 8;
    pub const EXTENDED_LIMITS: u32 = 9;
    pub const PROCESSOR_RATE: u32 = 15;

    // Límites.
    pub const PROCESS_TIME: u32 = 0x2;
    pub const JOB_TIME: u32 = 0x4;
    pub const ACTIVE: u32 = 0x8;
    pub const AFFINITY: u32 = 0x10;
    pub const PRIORITY: u32 = 0x20;
    pub const PROCESS_MEMORY: u32 = 0x100;
    pub const JOB_MEMORY: u32 = 0x200;
    pub const BREAKAWAY: u32 = 0x800;
    pub const SILENT_BREAKAWAY: u32 = 0x1000;
    pub const KILL_ON_CLOSE: u32 = 0x2000;
    /// Los que admite cada una de las dos formas de darlos.
    pub const BASIC_FLAGS: u32 = 0xFF;
    pub const EXTENDED_FLAGS: u32 = 0x7FFF;

    // Lo que no deja hacer a sus procesos.
    pub const NO_READ_CLIPBOARD: u32 = 0x2;
    pub const NO_WRITE_CLIPBOARD: u32 = 0x4;
    pub const NO_EXIT_WINDOWS: u32 = 0x80;
    pub const INTERFACE_FLAGS: u32 = 0xFF;

    // El reparto de la CPU.
    pub const RATE_ENABLED: u32 = 0x1;
    pub const RATE_WEIGHT: u32 = 0x2;
    pub const RATE_HARD: u32 = 0x4;
    pub const RATE_TELLS: u32 = 0x8;
    pub const RATE_RANGE: u32 = 0x10;

    // Avisos en el puerto.
    pub const MESSAGE_JOB_TIME: u32 = 1;
    pub const MESSAGE_PROCESS_TIME: u32 = 2;
    pub const MESSAGE_ACTIVE_LIMIT: u32 = 3;
    pub const MESSAGE_EMPTY: u32 = 4;
    pub const MESSAGE_NEW: u32 = 6;
    pub const MESSAGE_ENDED: u32 = 7;
    pub const MESSAGE_FAILED: u32 = 8;
    pub const MESSAGE_PROCESS_MEMORY: u32 = 9;
    pub const MESSAGE_JOB_MEMORY: u32 = 10;

    /// `JOBOBJECT_BASIC_AND_IO_ACCOUNTING_INFORMATION`. Sin lo de E/S es la otra.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct Accounting {
        pub user: i64,
        pub kernel: i64,
        pub period_user: i64,
        pub period_kernel: i64,
        pub faults: u32,
        pub total: u32,
        pub active: u32,
        pub terminated: u32,
        pub io: IoCounters,
    }

    pub const ACCOUNTING_SIZE: usize = 48;

    /// `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`, que empieza como la básica.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct Limits {
        /// En unidades de 100 ns.
        pub process_time: i64,
        pub job_time: i64,
        pub flags: u32,
        pub padding: u32,
        pub minimum_working_set: u64,
        pub maximum_working_set: u64,
        pub active: u32,
        pub padding2: u32,
        pub affinity: u64,
        /// Una de `priority`. En Win32 son otros números.
        pub priority: u32,
        pub scheduling: u32,
        pub io: IoCounters,
        pub process_memory: u64,
        pub job_memory: u64,
        pub peak_process: u64,
        pub peak_job: u64,
    }

    pub const BASIC_LIMITS_SIZE: usize = 64;

    const _: () = {
        assert!(size_of::<Accounting>() == 96);
        assert!(size_of::<Limits>() == 144);
    };
}

/// Lo que comparten `ws2_32` y el núcleo.
pub mod network {
    pub const TCP: u32 = 1;
    pub const UDP: u32 = 2;
    /// Ecos de ICMP. El puerto del otro extremo es el número del eco, y delante de los
    /// datos van cuatro bytes: al enviar, por cuántos equipos puede pasar y ceros; al
    /// recibir, el tipo, el código y por cuántos le quedaban a la respuesta.
    pub const ECHO: u32 = 3;
    pub const ECHO_HEADER: usize = 4;
    /// Los paquetes de un protocolo, que va detrás de la clase; con cero, los de todos.
    pub const RAW: u32 = 4;
    pub const PROTOCOL_SHIFT: u32 = 16;

    /// Estado de un socket: se puede leer, o enviar, sin esperar.
    pub const READABLE: u32 = 1;
    pub const WRITABLE: u32 = 2;

    /// Se añade a la clase de socket para que sea de IPv6.
    pub const LONG: u32 = 0x100;

    // Lo que se cambia con `NtSetSocket`.
    /// Con un cero, uno de IPv6 vale también para IPv4.
    pub const ONLY_LONG: u32 = 1;
    /// Recibir lo que se mande a un grupo, o dejar de hacerlo.
    pub const JOIN: u32 = 2;
    pub const LEAVE: u32 = 3;
    /// Por cuántos equipos puede pasar lo que se envíe, a uno y a un grupo.
    pub const HOPS: u32 = 4;
    pub const GROUP_HOPS: u32 = 5;
    /// Lo que se manda a un grupo llega también a los de este equipo.
    pub const GROUP_RETURNS: u32 = 6;
    /// Por el camino no se puede partir.
    pub const WHOLE: u32 = 7;
    /// En uno `RAW`, la cabecera de IP la pone el programa.
    pub const OWN_HEADER: u32 = 8;
    /// En uno `RAW`, recibe todo lo que pase por la tarjeta.
    pub const WATCH: u32 = 9;
    /// Al leer, da error si a lo que se envió han contestado que allí no atiende nadie, o que
    /// ha caducado por el camino.
    pub const NOBODY_FAILS: u32 = 10;
    pub const FAR_FAILS: u32 = 11;
    /// Con cada mensaje dice a qué dirección iba, y por cuántos equipos más podía pasar.
    pub const TELLS_PLACE: u32 = 12;
    pub const TELLS_HOPS: u32 = 13;
    /// Deja la conexión que tuviera, y puede hacer otra.
    pub const REUSE: u32 = 14;

    /// El número de la tarjeta, que acompaña a las direcciones que solo valen en su red.
    pub const CARD: u32 = 2;

    /// Opción de lectura: deja los datos donde están.
    pub const PEEK: u32 = 1;
    /// Y que en vez de un `Endpoint` se da un `Arrival`.
    pub const DETAILS: u32 = 2;

    // Lo que se puede dejar pendiente en un socket.
    pub const RECEIVE: u32 = 1;
    pub const SEND: u32 = 2;
    pub const ACCEPT: u32 = 3;
    pub const CONNECT: u32 = 4;
    /// Ya la ha hecho el programa por su cuenta: solo se anuncia su final. En `data_length`
    /// va lo que ha movido, y en `local_length` cómo ha acabado.
    pub const FINISHED: u32 = 5;
}

/// Una operación que puede quedar pendiente en un socket.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SocketRequest {
    /// Los trozos, como los `WSABUF`: su tamaño y dónde están. Al aceptar es uno, donde van
    /// los primeros datos y, detrás, las dos direcciones.
    pub buffers: u64,
    pub count: u32,
    /// `PEEK`.
    pub options: u32,
    /// Con quién, al enviar un datagrama y al conectar; o cero.
    pub to: u64,
    /// Al recibir, dónde dejar quién lo envía, como `sockaddr_in`, y su tamaño; o cero.
    pub from: u64,
    pub from_length: u64,
    /// Al aceptar, el socket que se queda con la conexión, cuántos de sus datos se esperan y
    /// cuánto se reserva para la primera dirección.
    pub socket: u64,
    pub data_length: u32,
    pub local_length: u32,
    /// Al recibir, dónde dejar los datos de control, como en `WSAMSG`; o cero.
    pub control: u64,
}

/// De quién viene un mensaje, y lo que el socket ha pedido saber de él.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Arrival {
    pub from: Endpoint,
    /// Cuántos bytes de `control` valen.
    pub length: u32,
    /// Varios `WSACMSGHDR`.
    pub control: [u8; Self::MOST],
}

impl Arrival {
    pub const MOST: usize = 64;
}

impl Default for Arrival {
    fn default() -> Self {
        Self {
            from: Endpoint::default(),
            length: 0,
            control: [0; Self::MOST],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct NetworkInformation {
    pub address: [u8; 4],
    pub mask: [u8; 4],
    pub gateway: [u8; 4],
    pub dns: [u8; 4],
    pub mac: [u8; 6],
    pub reserved: u16,
    pub traffic: Traffic,
    pub long: LongInformation,
}

/// Lo de IPv6, que se averigua aparte y puede faltar: entonces va a cero.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LongInformation {
    /// La que solo vale en esta red (`fe80::`).
    pub local: [u8; 16],
    pub addresses: [LongAddress; 4],
    pub gateway: [u8; 16],
    pub dns: [u8; 16],
}

/// Una de las que ha dado el encaminador.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LongAddress {
    pub address: [u8; 16],
    /// Cuántos bits son de la red. Con cero no hay dirección.
    pub length: u32,
    /// Segundos que le quedan, y los que se puede empezar a usar.
    pub valid: u32,
    pub preferred: u32,
}

/// Lo que ha pasado por la tarjeta desde el arranque.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Traffic {
    pub received: u64,
    pub received_bytes: u64,
    pub sent: u64,
    pub sent_bytes: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SocketInformation {
    pub local: Endpoint,
    pub peer: Endpoint,
    pub state: u32,
    /// `NTSTATUS` por el que ha dejado de servir, o cero.
    pub error: u32,
    /// Cuántos bytes hay por leer.
    pub available: u32,
    /// Lo que cabe en un paquete hasta el otro extremo.
    pub largest: u32,
}

/// Lo que se le pide a `\Device\Afd` para esperar por sockets. No está en la
/// documentación de Microsoft: sale del código de `wepoll` y de `mio`.
pub mod afd {
    pub const IOCTL_POLL: u32 = 0x12024;

    // Sucesos por los que se puede esperar.
    pub const RECEIVE: u32 = 0x01;
    pub const SEND: u32 = 0x04;
    /// El otro lado no enviará nada más.
    pub const DISCONNECT: u32 = 0x08;
    /// Hay una conexión nueva que aceptar.
    pub const ACCEPT: u32 = 0x80;
    /// La conexión se ha cortado.
    pub const ABORT: u32 = 0x10;
    /// Se ha cerrado el propio socket.
    pub const LOCAL_CLOSE: u32 = 0x20;
    pub const CONNECT: u32 = 0x40;
    pub const CONNECT_FAIL: u32 = 0x100;
}

/// `AFD_POLL_INFO` con un solo socket, que es como se usa.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct AfdPollInfo {
    /// Como el de `NtDelayExecution`.
    pub timeout: i64,
    pub count: u32,
    pub exclusive: u32,
    pub socket: u64,
    /// Los que se esperan y, al terminar, los que ha habido.
    pub events: u32,
    pub status: u32,
}

/// Extremo de una conexión, con el puerto en el orden de la máquina.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Endpoint {
    /// Una de IPv4 ocupa las cuatro primeras y deja las demás a cero.
    pub address: [u8; 16],
    /// La tarjeta, en las de IPv6 que solo valen en su red.
    pub scope: u32,
    pub port: u16,
    /// `V4` o `V6`.
    pub family: u16,
}

impl Endpoint {
    pub const V4: u16 = 2;
    pub const V6: u16 = 23;

    pub fn ip(&self) -> IpAddr {
        match self.family {
            Self::V6 => Ipv6Addr::from(self.address).into(),
            _ => {
                let [a, b, c, d, ..] = self.address;
                Ipv4Addr::new(a, b, c, d).into()
            }
        }
    }

    pub fn socket(&self) -> SocketAddr {
        match self.ip() {
            IpAddr::V6(ip) => SocketAddrV6::new(ip, self.port, 0, self.scope).into(),
            ip => SocketAddr::new(ip, self.port),
        }
    }
}

impl From<SocketAddr> for Endpoint {
    fn from(from: SocketAddr) -> Self {
        let mut address = [0; 16];
        let (family, scope) = match from {
            SocketAddr::V4(from) => {
                address[..4].copy_from_slice(&from.ip().octets());
                (Self::V4, 0)
            }
            SocketAddr::V6(from) => {
                address = from.ip().octets();
                (Self::V6, from.scope_id())
            }
        };
        Self {
            address,
            scope,
            port: from.port(),
            family,
        }
    }
}

/// Seudoidentificador del proceso actual.
pub const CURRENT_PROCESS: u64 = u64::MAX;
/// Seudoidentificador del hilo actual.
pub const CURRENT_THREAD: u64 = u64::MAX - 1;

pub mod memory {
    pub const COMMIT: u32 = 0x1000;
    pub const RESERVE: u32 = 0x2000;
    pub const DECOMMIT: u32 = 0x4000;
    pub const RELEASE: u32 = 0x8000;
    /// Propio de mi-os, con `RESERVE`: una pila, que recibe memoria según se usa. El
    /// inicio y el tamaño que devuelve son los de la reserva entera.
    pub const STACK: u32 = 0x0800_0000;

    pub const NO_ACCESS: u32 = 0x01;
    pub const READ_ONLY: u32 = 0x02;
    pub const READ_WRITE: u32 = 0x04;
    pub const EXECUTE: u32 = 0x10;
    pub const EXECUTE_READ: u32 = 0x20;
    pub const EXECUTE_READ_WRITE: u32 = 0x40;
    pub const WRITE_COPY: u32 = 0x08;
    pub const EXECUTE_WRITE_COPY: u32 = 0x80;

    pub const FREE: u32 = 0x1_0000;
    pub const PRIVATE: u32 = 0x2_0000;
    pub const MAPPED: u32 = 0x4_0000;
    pub const IMAGE: u32 = 0x100_0000;

    /// Atributo de sección: imagen ejecutable.
    pub const SEC_IMAGE: u32 = 0x0100_0000;
    /// La memoria se pide aparte, según haga falta.
    pub const SEC_RESERVE: u32 = 0x0400_0000;
}

pub mod notify {
    // Lo que se quiere saber.
    pub const FILE_NAME: u32 = 1;
    pub const DIRECTORY_NAME: u32 = 2;
    pub const ATTRIBUTES: u32 = 4;
    pub const SIZE: u32 = 8;
    pub const LAST_WRITE: u32 = 0x10;
    pub const CREATION: u32 = 0x40;
    pub const ALL: u32 = 0xFFF;

    // Lo que ha pasado.
    pub const ADDED: u32 = 1;
    pub const REMOVED: u32 = 2;
    pub const MODIFIED: u32 = 3;
    pub const RENAMED_OLD_NAME: u32 = 4;
    pub const RENAMED_NEW_NAME: u32 = 5;
}

pub mod file {
    pub const READ_DATA: u32 = 0x0001;
    pub const WRITE_DATA: u32 = 0x0002;
    pub const APPEND_DATA: u32 = 0x0004;
    pub const READ_ATTRIBUTES: u32 = 0x0080;
    pub const WRITE_ATTRIBUTES: u32 = 0x0100;
    pub const DELETE: u32 = 0x0001_0000;
    pub const SYNCHRONIZE: u32 = 0x0010_0000;
    pub const GENERIC_ALL: u32 = 0x1000_0000;
    pub const GENERIC_WRITE: u32 = 0x4000_0000;
    pub const GENERIC_READ: u32 = 0x8000_0000;

    pub const SHARE_READ: u32 = 1;
    pub const SHARE_WRITE: u32 = 2;
    pub const SHARE_DELETE: u32 = 4;

    pub const SUPERSEDE: u32 = 0;
    pub const OPEN: u32 = 1;
    pub const CREATE: u32 = 2;
    pub const OPEN_IF: u32 = 3;
    pub const OVERWRITE: u32 = 4;
    pub const OVERWRITE_IF: u32 = 5;

    /// Resultado de abrir, en `IoStatus::information`.
    pub const SUPERSEDED: u64 = 0;
    pub const OPENED: u64 = 1;
    pub const CREATED: u64 = 2;
    pub const OVERWRITTEN: u64 = 3;

    pub const DIRECTORY_FILE: u32 = 0x0001;
    pub const SYNCHRONOUS: u32 = 0x0020;
    /// Cualquiera de las dos formas de pedir operaciones que no queden pendientes.
    pub const SYNCHRONOUS_ANY: u32 = 0x0030;
    pub const NON_DIRECTORY_FILE: u32 = 0x0040;
    pub const DELETE_ON_CLOSE: u32 = 0x1000;
    /// Si es un enlace, abre el propio enlace y no a lo que lleva.
    pub const OPEN_REPARSE_POINT: u32 = 0x0020_0000;

    pub const ATTRIBUTE_READ_ONLY: u32 = 0x01;
    pub const ATTRIBUTE_DIRECTORY: u32 = 0x10;
    pub const ATTRIBUTE_ARCHIVE: u32 = 0x20;
    pub const ATTRIBUTE_NORMAL: u32 = 0x80;
    pub const ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

    // Clases de información.
    pub const DIRECTORY_INFORMATION: u32 = 1;
    pub const BASIC_INFORMATION: u32 = 4;
    pub const STANDARD_INFORMATION: u32 = 5;
    pub const DISPOSITION_INFORMATION: u32 = 13;
    pub const POSITION_INFORMATION: u32 = 14;
    /// Ruta sin la unidad: su longitud en bytes y el texto.
    pub const NAME_INFORMATION: u32 = 9;
    pub const RENAME_INFORMATION: u32 = 10;
    /// Propia de mi-os: el número que identifica el archivo en su volumen.
    pub const IDENTITY_INFORMATION: u32 = 1000;
    pub const END_OF_FILE_INFORMATION: u32 = 20;
    /// Une el archivo a un puerto: su identificador y la clave de los avisos.
    pub const COMPLETION_INFORMATION: u32 = 30;
    pub const COMPLETION_NOTIFICATION_INFORMATION: u32 = 41;
    /// Cómo lee y cómo espera un extremo de una tubería: dos números.
    pub const PIPE_INFORMATION: u32 = 23;
    pub const PIPE_LOCAL_INFORMATION: u32 = 24;
    /// Propia de mi-os: los procesos del cliente y del servidor de una tubería. Cero
    /// si no hay cliente.
    pub const PIPE_PROCESSES: u32 = 1001;
    /// No avisar al puerto de lo que termina antes de volver de la llamada.
    pub const SKIP_PORT_ON_SUCCESS: u32 = 1;
    /// Clases de volumen.
    pub const SIZE_INFORMATION: u32 = 3;
    pub const DEVICE_INFORMATION: u32 = 4;

    /// Posiciones especiales de `NtReadFile` y `NtWriteFile`.
    pub const AT_END: i64 = -1;
    pub const AT_CURRENT_POSITION: i64 = -2;

    pub const DEVICE_DISK: u32 = 0x07;
    pub const DEVICE_PIPE: u32 = 0x11;
    pub const DEVICE_NULL: u32 = 0x15;
    pub const DEVICE_CONSOLE: u32 = 0x50;
}

/// Enlaces a archivos: lo que en Windows es un punto de reanálisis de los simbólicos.
pub mod link {
    // Órdenes de `NtFsControlFile`.
    pub const SET: u32 = 0x9_00A4;
    pub const GET: u32 = 0x9_00A8;

    /// `IO_REPARSE_TAG_SYMLINK`.
    pub const TAG: u32 = 0xA000_000C;
    /// `IO_REPARSE_TAG_MOUNT_POINT`: el de `mklink /J`, a una carpeta y con la ruta entera.
    pub const MOUNT_TAG: u32 = 0xA000_0003;
    /// El destino es relativo a la carpeta del enlace.
    pub const RELATIVE: u16 = 1;
    /// Lo que hay antes de los textos. De `REPARSE_DATA_BUFFER`, en números de 16 bits: la
    /// etiqueta (dos), la longitud, un hueco, dónde está el destino y cuánto ocupa, lo mismo
    /// del que se enseña a la gente, y las opciones (dos).
    pub const HEADER: usize = 20;
    pub const MOUNT_HEADER: usize = 16;
    /// El principio, que no cuenta en su longitud.
    pub const START: usize = 8;
    pub const MAX_SIZE: usize = 16 << 10;
}

/// Tuberías con nombre.
pub mod pipe {
    /// Hacia dónde van los datos, visto desde el servidor.
    pub const INBOUND: u32 = 0;
    pub const OUTBOUND: u32 = 1;
    pub const DUPLEX: u32 = 2;

    pub const DISCONNECTED: u32 = 1;
    pub const LISTENING: u32 = 2;
    pub const CONNECTED: u32 = 3;
    pub const CLOSING: u32 = 4;

    // Órdenes de `NtFsControlFile`.
    pub const DISCONNECT: u32 = 0x11_0004;
    pub const LISTEN: u32 = 0x11_0008;
    pub const PEEK: u32 = 0x11_400C;
    pub const TRANSCEIVE: u32 = 0x11_C017;
    pub const WAIT: u32 = 0x11_0018;

    /// Donde empieza el nombre en lo que recibe `WAIT`: antes van el plazo, la longitud
    /// del nombre y si se dice algún plazo.
    pub const WAIT_NAME: usize = 14;
    pub const FOLDER: &str = r"\Device\NamedPipe\";
}

/// `FILE_PIPE_LOCAL_INFORMATION`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PipeLocalInformation {
    /// Uno si es de mensajes.
    pub messages: u32,
    pub configuration: u32,
    pub maximum: u32,
    pub instances: u32,
    pub incoming: u32,
    pub available: u32,
    pub outgoing: u32,
    pub room: u32,
    pub state: u32,
    /// Uno en el servidor.
    pub end: u32,
}

/// `FILE_PIPE_PEEK_BUFFER`, sin los datos, que van detrás.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PipePeek {
    pub state: u32,
    pub available: u32,
    pub messages: u32,
    pub message: u32,
}

/// Lo que recibe `pipe::WAIT` antes del nombre.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PipeWait {
    pub timeout: i64,
    pub name_length: u32,
    pub has_timeout: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct UnicodeString {
    /// En bytes, sin contar el nulo final.
    pub length: u16,
    pub maximum_length: u16,
    pub buffer: *mut u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ObjectAttributes {
    pub length: u32,
    pub root_directory: u64,
    pub object_name: *const UnicodeString,
    pub attributes: u32,
    pub security_descriptor: u64,
    pub security_quality_of_service: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct IoStatus {
    pub status: u64,
    pub information: u64,
}

/// `FILE_IO_COMPLETION_INFORMATION`: el aviso de un puerto de que una operación ha
/// terminado. En `kernel32` es un `OVERLAPPED_ENTRY`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct CompletionPacket {
    pub key: u64,
    /// Dirección del `OVERLAPPED` de la operación.
    pub context: u64,
    pub status: u64,
    pub information: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct FileBasicInformation {
    pub creation_time: i64,
    pub last_access_time: i64,
    pub last_write_time: i64,
    pub change_time: i64,
    pub attributes: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct FileStandardInformation {
    pub allocation_size: i64,
    pub end_of_file: i64,
    pub links: u32,
    pub delete_pending: u8,
    pub directory: u8,
    pub reserved: u16,
}

/// Va seguida del nombre, en UTF-16.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct FileDirectoryInformation {
    pub next_entry_offset: u32,
    pub file_index: u32,
    pub creation_time: i64,
    pub last_access_time: i64,
    pub last_write_time: i64,
    pub change_time: i64,
    pub end_of_file: i64,
    pub allocation_size: i64,
    pub attributes: u32,
    pub name_length: u32,
}

/// `FILE_RENAME_INFORMATION`; detrás va la ruta nueva, en UTF-16.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct FileRenameInformation {
    pub replace: u32,
    pub reserved: u32,
    pub root: u64,
    pub name_length: u32,
}

impl FileRenameInformation {
    pub const NAME: usize = 20;
}

/// `FILE_FS_SIZE_INFORMATION`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct VolumeSizeInformation {
    pub total: i64,
    pub free: i64,
    pub sectors_per_unit: u32,
    pub sector_size: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DeviceInformation {
    pub device_type: u32,
    pub characteristics: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MemoryBasicInformation {
    pub base: u64,
    pub allocation_base: u64,
    pub allocation_protection: u32,
    pub partition: u32,
    pub size: u64,
    pub state: u32,
    pub protection: u32,
    pub kind: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ThreadBasicInformation {
    pub exit_status: u64,
    pub teb: u64,
    pub process_id: u64,
    pub thread_id: u64,
    pub affinity: u64,
    pub priority: i32,
    /// Cuánto se aparta de la de su proceso, no una prioridad.
    pub base_priority: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ProcessBasicInformation {
    pub exit_status: u64,
    pub peb: u64,
    pub affinity: u64,
    pub base_priority: u64,
    pub process_id: u64,
    pub parent_id: u64,
}

/// `CLIENT_ID`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ClientId {
    pub process: u64,
    pub thread: u64,
}

/// Procesos que no son programas, con los identificadores que tienen en Windows: el
/// tiempo que la CPU descansa y los hilos del núcleo.
pub const IDLE_PROCESS: u64 = 0;
pub const SYSTEM_PROCESS: u64 = 4;

/// Clases de `NtQuerySystemInformation`.
pub mod system {
    pub const BASIC: u32 = 0;
    pub const PERFORMANCE: u32 = 2;
    pub const TIME_OF_DAY: u32 = 3;
    pub const PROCESSES: u32 = 5;
    pub const PROCESSOR_PERFORMANCE: u32 = 8;
    /// La ruta del programa de un proceso, dado su identificador: `ProcessImageName`.
    pub const PROCESS_IMAGE_NAME: u32 = 88;
    // Propias de mi-os: lo que ha trabajado el disco y de quién es cada conexión.
    pub const DISK: u32 = 1000;
    pub const CONNECTIONS: u32 = 1001;
}

/// El nombre que da Windows al volumen de `C:` en las rutas del núcleo.
pub const VOLUME_DEVICE: &str = r"\Device\HarddiskVolume1";

/// Pregunta y respuesta de `system::PROCESS_IMAGE_NAME`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ProcessImageName {
    pub process: u64,
    pub name: UnicodeString,
}

/// Respuesta de `system::DISK`. Los tiempos, en unidades de 100 ns desde el arranque.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DiskInformation {
    pub size: u64,
    pub reads: u64,
    pub writes: u64,
    pub read_bytes: u64,
    pub write_bytes: u64,
    pub read_time: i64,
    pub write_time: i64,
    pub idle_time: i64,
    /// Desde el arranque hasta la pregunta.
    pub elapsed: i64,
}

/// Una de las conexiones de `system::CONNECTIONS`. Los puertos, en el orden de la máquina.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ConnectionInformation {
    /// Cero si el programa ya la ha cerrado y solo falta despedirse.
    pub process: u64,
    pub created: i64,
    /// `network::TCP` o `network::UDP`.
    pub kind: u32,
    /// El de `MIB_TCP_STATE`; cero en UDP.
    pub state: u32,
    pub local: Endpoint,
    pub peer: Endpoint,
}

/// Clases de `NtQueryInformationProcess`.
pub mod process {
    pub const BASIC: u32 = 0;
    pub const IO_COUNTERS: u32 = 2;
    pub const MEMORY: u32 = 3;
    pub const TIMES: u32 = 4;
    /// `PROCESS_PRIORITY_CLASS`: dos bytes, el segundo uno de los de `priority`.
    pub const PRIORITY_CLASS: u32 = 18;
    pub const HANDLE_COUNT: u32 = 20;
    /// Solo para `NtSetInformationProcess`.
    pub const AFFINITY: u32 = 21;
    pub const SESSION: u32 = 24;
    pub const WOW64: u32 = 26;
    /// La ruta con la que se abrió, como `C:\\...`.
    pub const WIN32_IMAGE_NAME: u32 = 43;
    pub const COMMAND_LINE: u32 = 60;
}

/// Clases de prioridad de un proceso.
pub mod priority {
    pub const IDLE: u8 = 1;
    pub const NORMAL: u8 = 2;
    pub const HIGH: u8 = 3;
    pub const REAL_TIME: u8 = 4;
    pub const BELOW_NORMAL: u8 = 5;
    pub const ABOVE_NORMAL: u8 = 6;
}

/// Clases de `NtSetInformationThread`.
pub mod thread {
    /// Cuánto se aparta su prioridad de la de su proceso, de -2 a 2, o uno de los extremos.
    pub const BASE_PRIORITY: u32 = 3;
    pub const LOWEST_PRIORITY: i32 = -16;
    pub const HIGHEST_PRIORITY: i32 = 16;
    pub const AFFINITY: u32 = 4;
}

/// Solo hay una sesión, la de quien usa el equipo.
pub const SESSION: u32 = 1;

/// `SYSTEM_BASIC_INFORMATION`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SystemBasicInformation {
    pub reserved: u32,
    pub timer_resolution: u32,
    pub page_size: u32,
    pub physical_pages: u32,
    pub lowest_page: u32,
    pub highest_page: u32,
    pub granularity: u32,
    pub reserved1: u32,
    pub minimum_address: u64,
    pub maximum_address: u64,
    pub affinity: u64,
    pub processors: u64,
}

/// El principio de `SYSTEM_PERFORMANCE_INFORMATION`; lo demás va a cero.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SystemPerformanceInformation {
    pub idle_time: i64,
    pub read_bytes: u64,
    pub write_bytes: u64,
    pub other_bytes: u64,
    pub reads: u32,
    pub writes: u32,
    pub others: u32,
    pub available_pages: u32,
    pub committed_pages: u32,
    pub commit_limit: u32,
    pub peak_commitment: u32,
    pub faults: [u32; 13],
    pub paged_pool: u32,
    /// Lo que ocupa el núcleo.
    pub non_paged_pool: u32,
    pub rest: [u32; 48],
}

const _: () = assert!(size_of::<SystemPerformanceInformation>() == 312);

/// `SYSTEM_TIMEOFDAY_INFORMATION`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SystemTimeOfDayInformation {
    pub boot_time: i64,
    pub current_time: i64,
    pub zone_bias: i64,
    pub zone: u32,
    pub reserved: u32,
    pub boot_time_bias: u64,
    pub sleep_time_bias: u64,
}

/// `SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION`. El tiempo de núcleo incluye el de
/// descanso.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ProcessorPerformanceInformation {
    pub idle_time: i64,
    pub kernel_time: i64,
    pub user_time: i64,
    pub reserved: [i64; 2],
    pub interrupts: u64,
}

/// `IO_COUNTERS`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct IoCounters {
    pub reads: u64,
    pub writes: u64,
    pub others: u64,
    pub read_bytes: u64,
    pub write_bytes: u64,
    pub other_bytes: u64,
}

/// `VM_COUNTERS_EX`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct VmCounters {
    pub peak_virtual_size: u64,
    pub virtual_size: u64,
    pub page_faults: u64,
    pub peak_working_set: u64,
    pub working_set: u64,
    /// El máximo y el actual, de la paginada y de la que no lo es.
    pub quota: [u64; 4],
    pub pagefile: u64,
    pub peak_pagefile: u64,
    /// No está en `VM_COUNTERS`, que se queda en el anterior.
    pub private: u64,
}

/// `KERNEL_USER_TIMES`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ProcessTimes {
    pub created: i64,
    pub exited: i64,
    pub kernel: i64,
    pub user: i64,
}

/// `SYSTEM_PROCESS_INFORMATION`. Detrás van sus hilos y después su nombre.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SystemProcessInformation {
    pub next: u32,
    pub threads: u32,
    pub private_working_set: u64,
    pub hard_faults: u32,
    pub peak_threads: u32,
    pub cycles: u64,
    pub created: i64,
    pub user_time: i64,
    pub kernel_time: i64,
    pub name: UnicodeString,
    pub base_priority: u64,
    pub id: u64,
    pub parent: u64,
    pub handles: u32,
    pub session: u32,
    pub key: u64,
    pub memory: VmCounters,
    pub io: IoCounters,
}

const _: () = assert!(size_of::<SystemProcessInformation>() == 256);

/// `SYSTEM_THREAD_INFORMATION`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SystemThreadInformation {
    pub kernel_time: i64,
    pub user_time: i64,
    pub created: i64,
    pub wait_time: u64,
    pub start: u64,
    pub id: ClientId,
    pub priority: i32,
    pub base_priority: i32,
    pub switches: u32,
    pub state: u32,
    pub wait_reason: u64,
}

const _: () = assert!(size_of::<SystemThreadInformation>() == 80);

/// Código de salida de lo que sigue en marcha.
pub const STILL_ACTIVE: Status = Status(0x103);

/// `EXCEPTION_RECORD`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ExceptionRecord {
    pub code: u32,
    pub flags: u32,
    pub next: u64,
    pub address: u64,
    pub parameter_count: u32,
    pub reserved: u32,
    pub parameters: [u64; 15],
}

impl ExceptionRecord {
    pub const NONCONTINUABLE: u32 = 1;
    /// Se está desmontando la pila, no buscando quien atienda la excepción.
    pub const UNWINDING: u32 = 2;
    /// Hasta el final de la pila.
    pub const EXIT_UNWIND: u32 = 4;
    /// Esta función es el destino.
    pub const TARGET_UNWIND: u32 = 0x20;
}

/// `RUNTIME_FUNCTION`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RuntimeFunction {
    pub begin: u32,
    pub end: u32,
    pub unwind: u32,
}

/// `DISPATCHER_CONTEXT`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Dispatcher {
    pub control_pc: u64,
    pub image_base: u64,
    pub function: *const RuntimeFunction,
    pub establisher_frame: u64,
    pub target_ip: u64,
    pub context: *mut Context,
    pub handler: u64,
    pub handler_data: u64,
    pub history: u64,
    pub scope_index: u32,
    pub fill: u32,
}

/// `CONTEXT`: todos los registros de un hilo.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
pub struct Context {
    pub home: [u64; 6],
    pub flags: u32,
    pub mxcsr: u32,
    pub cs: u16,
    pub ds: u16,
    pub es: u16,
    pub fs: u16,
    pub gs: u16,
    pub ss: u16,
    pub rflags: u32,
    pub debug: [u64; 6],
    /// RAX, RCX, RDX, RBX, RSP, RBP, RSI, RDI y de R8 a R15.
    pub registers: [u64; 16],
    pub rip: u64,
    /// Registros x87 y SSE en el formato de `fxsave`.
    pub float: [u8; 512],
    pub vector: [u128; 26],
    pub vector_control: u64,
    pub debug_control: u64,
    pub last_branch: [u64; 4],
}

impl Context {
    /// Contexto completo: control, enteros, segmentos y coma flotante.
    pub const FULL: u32 = 0x10_000F;
    pub const RSP: usize = 4;
}

/// Lo que hay en la pila al entrar en el repartidor de excepciones: el contexto, la
/// excepción y un marco como el que deja una interrupción.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
pub struct ExceptionFrame {
    pub home: [u64; 4],
    pub context: Context,
    pub record: ExceptionRecord,
    pub padding: u64,
    pub rip: u64,
    pub cs: u64,
    pub rflags: u64,
    pub rsp: u64,
    pub ss: u64,
    pub end: u64,
}

impl ExceptionFrame {
    pub fn new(context: Context, record: ExceptionRecord) -> Self {
        Self {
            home: [0; 4],
            context,
            record,
            padding: 0,
            rip: context.rip,
            cs: context.cs as u64,
            rflags: context.rflags as u64,
            rsp: context.registers[Context::RSP],
            ss: context.ss as u64,
            end: 0,
        }
    }
}

/// Bloque de entorno del hilo; en modo usuario, GS apunta a él.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Teb {
    pub exception_list: u64,
    pub stack_base: u64,
    pub stack_limit: u64,
    pub reserved0: [u64; 3],
    pub self_pointer: u64,
    pub environment: u64,
    pub process_id: u64,
    pub thread_id: u64,
    pub rpc_handle: u64,
    pub tls_pointer: u64,
    pub peb: u64,
    pub last_error: u32,
}

impl Teb {
    /// El último `NTSTATUS` convertido en error de Win32.
    pub const LAST_STATUS: usize = 0x1250;
    /// Las 64 primeras ranuras de `TlsAlloc` y, aparte, un puntero a las demás.
    pub const TLS_SLOTS: usize = 0x1480;
    pub const TLS_EXPANSION: usize = 0x1780;
    pub const FLS_SLOTS: usize = 0x17C8;
    /// La fibra en marcha. Si el hilo no es una fibra, `NO_FIBER`.
    pub const FIBER: usize = 0x20;
    pub const NO_FIBER: u64 = 0x1E00;
}

/// Selector del segmento cuyo límite es el número del procesador.
pub const PROCESSOR_SEGMENT: u32 = 0x53;

/// Bloque de entorno del proceso.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Peb {
    pub flags: u64,
    pub mutant: u64,
    pub image_base: u64,
    pub loader_data: u64,
    pub parameters: *mut ProcessParameters,
    pub sub_system_data: u64,
    pub process_heap: u64,
}

impl Peb {
    /// Subsistema del programa: 2 con ventanas, 3 de consola.
    pub const SUBSYSTEM: u64 = 0x128;
    /// Cuántos procesadores hay.
    pub const PROCESSORS: u64 = 0xB8;
}

/// Petición de `CREATE_USER_PROCESS`, propia de mi-os.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct NewProcess {
    pub image_path: UnicodeString,
    pub command_line: UnicodeString,
    pub current_directory: UnicodeString,
    pub environment: *const u16,
    /// En unidades de 16 bits, con el nulo doble final.
    pub environment_length: u64,
    pub standard: [u64; 3],
    pub inherit: u32,
    pub suspended: u32,
    /// Combinación de `NewProcess::NEW_GROUP` y `NewProcess::NO_CONSOLE`, y desde
    /// `NewProcess::PRIORITY` su clase de prioridad, o cero si no se elige.
    pub flags: u64,
    /// Resultado.
    pub process: u64,
    pub thread: u64,
    pub process_id: u64,
    pub thread_id: u64,
    /// La consola nueva a la que le falta su ventana, o cero.
    pub console: u64,
    /// La consola virtual en la que se abre, o cero.
    pub pseudo_console: u64,
    /// El proceso del que hereda, o cero si es de quien lo crea.
    pub parent: u64,
    /// Los únicos identificadores que hereda, si se dicen.
    pub handles: *const u64,
    pub handle_count: u64,
    /// Los trabajos en los que nace, además de los de quien lo crea.
    pub jobs: *const u64,
    pub job_count: u64,
}

impl NewProcess {
    /// Empieza un grupo, que además no hace caso de Ctrl+C.
    pub const NEW_GROUP: u64 = 1;
    /// No le llegan los avisos de la consola.
    pub const NO_CONSOLE: u64 = 2;
    /// Con una consola nueva, en su propia ventana.
    pub const NEW_CONSOLE: u64 = 4;
    /// Fuera de los trabajos de quien lo crea, si lo permiten.
    pub const LEAVES_JOBS: u64 = 8;
    /// Bit en el que empieza la clase de prioridad.
    pub const PRIORITY: u32 = 8;
}

/// Consola: operaciones de `CONSOLE_CONTROL`, propias de mi-os, y sus datos, que
/// son los de Win32.
pub mod console {
    /// Lee texto UTF-16: (destino, máximo, *`ReadControl`).
    pub const READ: u32 = 0;
    /// Lee sucesos: (destino, máximo, *leídos, `PEEK` y `NO_WAIT`).
    pub const READ_RECORDS: u32 = 1;
    /// Añade sucesos: (origen, cuántos).
    pub const WRITE_RECORDS: u32 = 2;
    pub const FLUSH: u32 = 3;
    /// (*cuántos sucesos hay)
    pub const COUNT: u32 = 4;
    /// (*modo)
    pub const GET_MODE: u32 = 5;
    /// (modo)
    pub const SET_MODE: u32 = 6;
    /// (*`ScreenInfo`)
    pub const GET_SCREEN: u32 = 7;
    /// (columna, fila)
    pub const SET_POSITION: u32 = 8;
    /// (color)
    pub const SET_ATTRIBUTE: u32 = 9;
    /// (altura en porcentaje, visible)
    pub const SET_CURSOR: u32 = 10;
    /// Lee o escribe celdas: (*`CharInfo`, cuántas, columna, fila).
    pub const READ_CELLS: u32 = 11;
    pub const WRITE_CELLS: u32 = 12;
    /// (destino, máximo, *longitud) y (origen, longitud)
    pub const GET_TITLE: u32 = 13;
    pub const SET_TITLE: u32 = 14;
    /// Función que atiende Ctrl+C en este proceso: (dirección)
    pub const SET_HANDLER: u32 = 15;
    /// (sí o no)
    pub const IGNORE_CONTROL_C: u32 = 16;
    /// (suceso, grupo)
    pub const SEND_CONTROL: u32 = 17;
    /// (destino, máximo, *cuántos)
    pub const PROCESSES: u32 = 18;
    /// Une este proceso a una consola o lo separa: (`DETACH`..., proceso, *consola nueva)
    pub const ATTACH: u32 = 19;
    /// Enseña una consola en una ventana de este proceso: (consola, ventana, *`Host`)
    pub const HOST: u32 = 20;
    /// Cambia de tamaño una consola con ventana: (columnas, filas)
    pub const RESIZE: u32 = 21;
    /// Mira líneas anteriores, o posteriores si es negativo: (cuántas)
    pub const LOOK: u32 = 22;
    /// Marca texto: (`UNSELECT`..., columna, fila)
    pub const SELECT: u32 = 23;
    /// El texto marcado: (destino, máximo, *longitud)
    pub const SELECTED: u32 = 24;
    /// Termina los procesos unidos a la consola.
    pub const CLOSE: u32 = 25;
    /// La ventana en la que se ve la consola de este proceso, o cero: (*ventana)
    pub const WINDOW: u32 = 26;
    /// Una consola virtual, que otro programa enseña a su manera: (columnas, filas,
    /// *identificador)
    pub const NEW_PSEUDO: u32 = 27;
    /// Lo que hay que mandar al terminal que la enseña: (destino, máximo, *cuánto). Espera a
    /// que haya algo, y no da nada cuando ya no va a haber más.
    pub const READ_PSEUDO: u32 = 28;
    /// Acaba con ella. Con un uno, no hasta que salgan todos sus programas: (esperar)
    pub const CLOSE_PSEUDO: u32 = 29;

    // De `ATTACH`. A la de otro proceso, que con `PARENT` es el que ha creado este.
    pub const DETACH: u32 = 0;
    pub const OF_PROCESS: u32 = 1;
    pub const NEW: u32 = 2;
    pub const PARENT: u32 = u32::MAX;

    // De `SELECT`.
    pub const UNSELECT: u32 = 0;
    pub const START: u32 = 1;
    pub const EXTEND: u32 = 2;

    // Mensajes para la ventana de una consola: ha cambiado el título, y ya no queda nadie.
    pub const TITLE_CHANGED: u32 = 0x8001;
    pub const ENDED: u32 = 0x8002;

    pub const PEEK: u32 = 1;
    pub const NO_WAIT: u32 = 2;

    pub const PROCESSED_INPUT: u32 = 0x1;
    pub const LINE_INPUT: u32 = 0x2;
    pub const ECHO_INPUT: u32 = 0x4;
    /// Las teclas especiales llegan como secuencias de escape.
    pub const VIRTUAL_INPUT: u32 = 0x200;
    pub const DEFAULT_INPUT: u32 = 0x1F7;

    pub const PROCESSED_OUTPUT: u32 = 0x1;
    pub const WRAP_OUTPUT: u32 = 0x2;
    /// Se entienden las secuencias de escape.
    pub const VIRTUAL_OUTPUT: u32 = 0x4;
    pub const NO_AUTO_RETURN: u32 = 0x8;
    pub const DEFAULT_OUTPUT: u32 = PROCESSED_OUTPUT | WRAP_OUTPUT;

    pub const CONTROL_C: u32 = 0;
    pub const CONTROL_BREAK: u32 = 1;
    pub const CONTROL_CLOSE: u32 = 2;

    // Estado de las teclas modificadoras.
    pub const RIGHT_ALT: u32 = 0x1;
    pub const LEFT_ALT: u32 = 0x2;
    pub const RIGHT_CONTROL: u32 = 0x4;
    pub const LEFT_CONTROL: u32 = 0x8;
    pub const SHIFT: u32 = 0x10;
    pub const NUM_LOCK: u32 = 0x20;
    pub const SCROLL_LOCK: u32 = 0x40;
    pub const CAPS_LOCK: u32 = 0x80;
    pub const ENHANCED: u32 = 0x100;

    /// `INPUT_RECORD`.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct InputRecord {
        pub kind: u16,
        pub padding: u16,
        pub down: u32,
        pub repeat: u16,
        pub key: u16,
        pub scan: u16,
        pub character: u16,
        pub state: u32,
    }

    impl InputRecord {
        pub const KEY: u16 = 1;
    }

    /// Lo que cambia una lectura de texto.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct ReadControl {
        /// Unidades que ya hay en el destino y en la pantalla.
        pub initial: u32,
        /// Caracteres de control que terminan la lectura: un bit por cada uno.
        pub wakeup: u32,
        /// Resultado: unidades leídas.
        pub count: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct ScreenInfo {
        pub columns: u16,
        pub rows: u16,
        pub column: u16,
        pub row: u16,
        pub attribute: u16,
        pub cursor_size: u16,
        pub cursor_visible: u32,
    }

    /// Lo que recibe quien enseña una consola en su ventana.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct Host {
        pub input: u64,
        pub output: u64,
        /// Lo que mide cada letra.
        pub width: u32,
        pub height: u32,
    }

    /// `CHAR_INFO`.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct CharInfo {
        pub character: u16,
        pub attribute: u16,
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ProcessParameters {
    pub maximum_length: u32,
    pub length: u32,
    pub flags: u32,
    pub debug_flags: u32,
    pub console: u64,
    pub console_flags: u64,
    pub standard_input: u64,
    pub standard_output: u64,
    pub standard_error: u64,
    pub current_directory: UnicodeString,
    pub current_directory_handle: u64,
    pub dll_path: UnicodeString,
    pub image_path: UnicodeString,
    pub command_line: UnicodeString,
    pub environment: *mut u16,
}

// Posiciones que los programas de Windows dan por fijas.
const _: () = {
    use core::mem::offset_of;
    assert!(offset_of!(Teb, self_pointer) == 0x30);
    assert!(offset_of!(Teb, peb) == 0x60);
    assert!(offset_of!(Teb, last_error) == 0x68);
    assert!(size_of::<Context>() == 0x4D0);
    assert!(offset_of!(Context, registers) == 0x78);
    assert!(offset_of!(Context, rip) == 0xF8);
    assert!(offset_of!(Context, float) == 0x100);
    assert!(size_of::<ExceptionRecord>() == 0x98);
    // `ntdll` repite estas dos en ensamblador.
    assert!(offset_of!(ExceptionFrame, record) == 0x4F0);
    assert!(offset_of!(ExceptionFrame, rip) == 0x590);
    assert!(offset_of!(Peb, image_base) == 0x10);
    assert!(offset_of!(Peb, process_heap) == 0x30);
    assert!(offset_of!(ProcessParameters, standard_output) == 0x28);
    assert!(offset_of!(ProcessParameters, command_line) == 0x70);
    assert!(offset_of!(ProcessParameters, environment) == 0x80);
    assert!(size_of::<FileDirectoryInformation>() == 64);
    assert!(size_of::<ObjectAttributes>() == 48);
};

/// Versión de Windows que se declara: la 10, como Windows a los programas que no
/// dicen conocer otra más nueva.
pub const WINDOWS_VERSION: [u32; 3] = [10, 0, 19045];
