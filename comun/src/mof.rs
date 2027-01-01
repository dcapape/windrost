//! The events of the kernel ("NT Kernel Logger"): their classes, and what each one has inside. They
//! are the MOF classes that Microsoft documents, and the versions that Windows 11 uses now, as it
//! declares them itself (`root\wmi`). An event may have something more behind.

use crate::trace::Guid;

/// `TDH_IN_TYPE`: how the data is kept.
pub mod input {
    pub const NONE: u16 = 0;
    pub const UNICODE_STRING: u16 = 1;
    pub const ANSI_STRING: u16 = 2;
    pub const INT8: u16 = 3;
    pub const UINT8: u16 = 4;
    pub const INT16: u16 = 5;
    pub const UINT16: u16 = 6;
    pub const INT32: u16 = 7;
    pub const UINT32: u16 = 8;
    pub const INT64: u16 = 9;
    pub const UINT64: u16 = 10;
    pub const FLOAT: u16 = 11;
    pub const DOUBLE: u16 = 12;
    pub const BOOLEAN: u16 = 13;
    pub const BINARY: u16 = 14;
    pub const GUID: u16 = 15;
    pub const POINTER: u16 = 16;
    pub const FILE_TIME: u16 = 17;
    pub const SYSTEM_TIME: u16 = 18;
    pub const SID: u16 = 19;
    pub const HEX32: u16 = 20;
    pub const HEX64: u16 = 21;
    pub const MANIFEST_COUNTED_STRING: u16 = 22;
    pub const MANIFEST_COUNTED_ANSI_STRING: u16 = 23;
    pub const MANIFEST_COUNTED_BINARY: u16 = 25;
    pub const COUNTED_STRING: u16 = 300;
    pub const COUNTED_ANSI_STRING: u16 = 301;
    pub const REVERSED_COUNTED_STRING: u16 = 302;
    pub const REVERSED_COUNTED_ANSI_STRING: u16 = 303;
    pub const REST_STRING: u16 = 304;
    pub const REST_ANSI_STRING: u16 = 305;
    pub const UNICODE_CHAR: u16 = 306;
    pub const ANSI_CHAR: u16 = 307;
    pub const SIZE_T: u16 = 308;
    pub const HEX_DUMP: u16 = 309;
    pub const WBEM_SID: u16 = 310;
}

/// `TDH_OUT_TYPE`: how it is shown.
pub mod output {
    pub const NONE: u16 = 0;
    pub const STRING: u16 = 1;
    pub const DATE_TIME: u16 = 2;
    pub const BYTE: u16 = 3;
    pub const UNSIGNED_BYTE: u16 = 4;
    pub const SHORT: u16 = 5;
    pub const UNSIGNED_SHORT: u16 = 6;
    pub const INT: u16 = 7;
    pub const UNSIGNED_INT: u16 = 8;
    pub const LONG: u16 = 9;
    pub const UNSIGNED_LONG: u16 = 10;
    pub const FLOAT: u16 = 11;
    pub const DOUBLE: u16 = 12;
    pub const BOOLEAN: u16 = 13;
    pub const GUID: u16 = 14;
    pub const HEX_BINARY: u16 = 15;
    pub const HEX8: u16 = 16;
    pub const HEX16: u16 = 17;
    pub const HEX32: u16 = 18;
    pub const HEX64: u16 = 19;
    pub const PID: u16 = 20;
    pub const TID: u16 = 21;
    pub const PORT: u16 = 22;
    pub const IPV4: u16 = 23;
    pub const IPV6: u16 = 24;
    pub const SOCKET_ADDRESS: u16 = 25;
    pub const CIM_DATE_TIME: u16 = 26;
    pub const ETW_TIME: u16 = 27;
    pub const XML: u16 = 28;
    pub const ERROR_CODE: u16 = 29;
    pub const WIN32_ERROR: u16 = 30;
    pub const NT_STATUS: u16 = 31;
    pub const HRESULT: u16 = 32;
    pub const PLAIN_DATE_TIME: u16 = 33;
    pub const JSON: u16 = 34;
    pub const UTF8: u16 = 35;
    pub const PKCS7: u16 = 36;
    pub const CODE_POINTER: u16 = 37;
    pub const DATE_TIME_UTC: u16 = 38;
    pub const REDUCED_STRING: u16 = 300;
    pub const NO_PRINT: u16 = 301;
}

/// Those that emit them.
pub mod class {
    use super::Guid;

    /// 68fdd900-4a3e-11d1-84f4-0000f80464e3
    pub const EVENT_TRACE: Guid = [
        0x00, 0xD9, 0xFD, 0x68, 0x3E, 0x4A, 0xD1, 0x11, 0x84, 0xF4, 0x00, 0x00, 0xF8, 0x04, 0x64,
        0xE3,
    ];
    /// 3d6fa8d0-fe05-11d0-9dda-00c04fd7ba7c
    pub const PROCESS: Guid = [
        0xD0, 0xA8, 0x6F, 0x3D, 0x05, 0xFE, 0xD0, 0x11, 0x9D, 0xDA, 0x00, 0xC0, 0x4F, 0xD7, 0xBA,
        0x7C,
    ];
    /// 3d6fa8d1-fe05-11d0-9dda-00c04fd7ba7c
    pub const THREAD: Guid = [
        0xD1, 0xA8, 0x6F, 0x3D, 0x05, 0xFE, 0xD0, 0x11, 0x9D, 0xDA, 0x00, 0xC0, 0x4F, 0xD7, 0xBA,
        0x7C,
    ];
    /// 2cb15d1d-5fc1-11d2-abe1-00a0c911f518
    pub const IMAGE: Guid = [
        0x1D, 0x5D, 0xB1, 0x2C, 0xC1, 0x5F, 0xD2, 0x11, 0xAB, 0xE1, 0x00, 0xA0, 0xC9, 0x11, 0xF5,
        0x18,
    ];
    /// 3d6fa8d4-fe05-11d0-9dda-00c04fd7ba7c
    pub const DISK_IO: Guid = [
        0xD4, 0xA8, 0x6F, 0x3D, 0x05, 0xFE, 0xD0, 0x11, 0x9D, 0xDA, 0x00, 0xC0, 0x4F, 0xD7, 0xBA,
        0x7C,
    ];
    /// 90cbdc39-4a3e-11d1-84f4-0000f80464e3
    pub const FILE_IO: Guid = [
        0x39, 0xDC, 0xCB, 0x90, 0x3E, 0x4A, 0xD1, 0x11, 0x84, 0xF4, 0x00, 0x00, 0xF8, 0x04, 0x64,
        0xE3,
    ];
    /// 3d6fa8d3-fe05-11d0-9dda-00c04fd7ba7c
    pub const PAGE_FAULT: Guid = [
        0xD3, 0xA8, 0x6F, 0x3D, 0x05, 0xFE, 0xD0, 0x11, 0x9D, 0xDA, 0x00, 0xC0, 0x4F, 0xD7, 0xBA,
        0x7C,
    ];
    /// 9a280ac0-c8e0-11d1-84e2-00c04fb998a2
    pub const TCP_IP: Guid = [
        0xC0, 0x0A, 0x28, 0x9A, 0xE0, 0xC8, 0xD1, 0x11, 0x84, 0xE2, 0x00, 0xC0, 0x4F, 0xB9, 0x98,
        0xA2,
    ];
    /// bf3a50c5-a9c9-4988-a005-2df0b7c80f80
    pub const UDP_IP: Guid = [
        0xC5, 0x50, 0x3A, 0xBF, 0xC9, 0xA9, 0x88, 0x49, 0xA0, 0x05, 0x2D, 0xF0, 0xB7, 0xC8, 0x0F,
        0x80,
    ];
    /// ce1dbfb4-137e-4da6-87b0-3f59aa102cbc
    pub const PERF_INFO: Guid = [
        0xB4, 0xBF, 0x1D, 0xCE, 0x7E, 0x13, 0xA6, 0x4D, 0x87, 0xB0, 0x3F, 0x59, 0xAA, 0x10, 0x2C,
        0xBC,
    ];
    /// ae53722e-c863-11d2-8659-00c04fa321a1
    pub const REGISTRY: Guid = [
        0x2E, 0x72, 0x53, 0xAE, 0x63, 0xC8, 0xD2, 0x11, 0x86, 0x59, 0x00, 0xC0, 0x4F, 0xA3, 0x21,
        0xA1,
    ];
    /// 01853a65-418f-4f36-aefc-dc0f1d2fd235
    pub const CONFIG: Guid = [
        0x65, 0x3A, 0x85, 0x01, 0x8F, 0x41, 0x36, 0x4F, 0xAE, 0xFC, 0xDC, 0x0F, 0x1D, 0x2F, 0xD2,
        0x35,
    ];
    /// 45d8cccd-539f-4b72-a8b7-5c683142609a
    pub const ALPC: Guid = [
        0xCD, 0xCC, 0xD8, 0x45, 0x9F, 0x53, 0x72, 0x4B, 0xA8, 0xB7, 0x5C, 0x68, 0x31, 0x42, 0x60,
        0x9A,
    ];
    /// d837ca92-12b9-44a5-ad6a-3a65b3578aa8
    pub const SPLIT_IO: Guid = [
        0x92, 0xCA, 0x37, 0xD8, 0xB9, 0x12, 0xA5, 0x44, 0xAD, 0x6A, 0x3A, 0x65, 0xB3, 0x57, 0x8A,
        0xA8,
    ];
}

pub struct Class {
    pub name: &'static str,
    pub guid: Guid,
    pub version: u8,
    pub groups: &'static [Group],
}

/// The kinds of event that have the same inside.
pub struct Group {
    pub events: &'static [(u8, &'static str)],
    pub fields: &'static [Field],
}

pub struct Field {
    pub name: &'static str,
    pub input: u16,
    pub output: u16,
    pub count: u16,
}

const fn field(name: &'static str, input: u16, output: u16, count: u16) -> Field {
    Field {
        name,
        input,
        output,
        count,
    }
}

/// What an event has inside, and what it is called.
pub fn find(
    guid: &Guid,
    version: u8,
    kind: u8,
) -> Option<(&'static Class, &'static Group, &'static str)> {
    let class = CLASSES
        .iter()
        .find(|one| one.guid == *guid && one.version == version)?;
    class.groups.iter().find_map(|group| {
        let name = group.events.iter().find(|one| one.0 == kind)?.1;
        Some((class, group, name))
    })
}

pub static CLASSES: [Class; 20] = [
    Class {
        name: "EventTraceEvent",
        guid: class::EVENT_TRACE,
        version: 2,
        groups: &[Group {
            events: &[(0, "Header")],
            fields: &[
                field("BufferSize", input::UINT32, output::NONE, 1),
                field("Version", input::UINT32, output::NONE, 1),
                field("ProviderVersion", input::UINT32, output::NONE, 1),
                field("NumberOfProcessors", input::UINT32, output::NONE, 1),
                field("EndTime", input::UINT64, output::NONE, 1),
                field("TimerResolution", input::UINT32, output::NONE, 1),
                field("MaxFileSize", input::UINT32, output::NONE, 1),
                field("LogFileMode", input::UINT32, output::HEX32, 1),
                field("BuffersWritten", input::UINT32, output::NONE, 1),
                field("StartBuffers", input::UINT32, output::NONE, 1),
                field("PointerSize", input::UINT32, output::NONE, 1),
                field("EventsLost", input::UINT32, output::NONE, 1),
                field("CPUSpeed", input::UINT32, output::NONE, 1),
                field("LoggerName", input::POINTER, output::NONE, 1),
                field("LogFileName", input::POINTER, output::NONE, 1),
                field("TimeZoneInformation", input::UINT8, output::NO_PRINT, 176),
                field("BootTime", input::UINT64, output::NONE, 1),
                field("PerfFreq", input::UINT64, output::NONE, 1),
                field("StartTime", input::UINT64, output::NONE, 1),
                field("ReservedFlags", input::UINT32, output::NONE, 1),
                field("BuffersLost", input::UINT32, output::NONE, 1),
            ],
        }],
    },
    Class {
        name: "Process",
        guid: class::PROCESS,
        version: 4,
        groups: &[Group {
            events: &[
                (1, "Start"),
                (2, "End"),
                (3, "DCStart"),
                (4, "DCEnd"),
                (39, "Defunct"),
            ],
            fields: &[
                field("UniqueProcessKey", input::POINTER, output::NONE, 1),
                field("ProcessId", input::UINT32, output::HEX32, 1),
                field("ParentId", input::UINT32, output::HEX32, 1),
                field("SessionId", input::UINT32, output::NONE, 1),
                field("ExitStatus", input::INT32, output::NONE, 1),
                field("DirectoryTableBase", input::POINTER, output::NONE, 1),
                field("Flags", input::UINT32, output::NONE, 1),
                field("UserSID", input::WBEM_SID, output::STRING, 1),
                field("ImageFileName", input::ANSI_STRING, output::NONE, 1),
                field("CommandLine", input::UNICODE_STRING, output::NONE, 1),
                field("PackageFullName", input::UNICODE_STRING, output::NONE, 1),
                field("ApplicationId", input::UNICODE_STRING, output::NONE, 1),
            ],
        }],
    },
    Class {
        name: "Process",
        guid: class::PROCESS,
        version: 3,
        groups: &[Group {
            events: &[
                (1, "Start"),
                (2, "End"),
                (3, "DCStart"),
                (4, "DCEnd"),
                (39, "Defunct"),
            ],
            fields: &[
                field("UniqueProcessKey", input::POINTER, output::NONE, 1),
                field("ProcessId", input::UINT32, output::HEX32, 1),
                field("ParentId", input::UINT32, output::HEX32, 1),
                field("SessionId", input::UINT32, output::NONE, 1),
                field("ExitStatus", input::INT32, output::NONE, 1),
                field("DirectoryTableBase", input::POINTER, output::NONE, 1),
                field("UserSID", input::WBEM_SID, output::STRING, 1),
                field("ImageFileName", input::ANSI_STRING, output::NONE, 1),
                field("CommandLine", input::UNICODE_STRING, output::NONE, 1),
            ],
        }],
    },
    Class {
        name: "Thread",
        guid: class::THREAD,
        version: 3,
        groups: &[Group {
            events: &[(1, "Start"), (2, "End"), (3, "DCStart"), (4, "DCEnd")],
            fields: &[
                field("ProcessId", input::UINT32, output::HEX32, 1),
                field("TThreadId", input::UINT32, output::HEX32, 1),
                field("StackBase", input::POINTER, output::NONE, 1),
                field("StackLimit", input::POINTER, output::NONE, 1),
                field("UserStackBase", input::POINTER, output::NONE, 1),
                field("UserStackLimit", input::POINTER, output::NONE, 1),
                field("Affinity", input::POINTER, output::NONE, 1),
                field("Win32StartAddr", input::POINTER, output::NONE, 1),
                field("TebBase", input::POINTER, output::NONE, 1),
                field("SubProcessTag", input::UINT32, output::HEX32, 1),
                field("BasePriority", input::UINT8, output::NONE, 1),
                field("PagePriority", input::UINT8, output::NONE, 1),
                field("IoPriority", input::UINT8, output::NONE, 1),
                field("ThreadFlags", input::UINT8, output::NONE, 1),
                // Windows declares it in the fourth one, but it is already in this one.
                field("ThreadName", input::UNICODE_STRING, output::NONE, 1),
            ],
        }],
    },
    Class {
        name: "Thread",
        guid: class::THREAD,
        version: 2,
        groups: &[
            Group {
                events: &[(36, "CSwitch")],
                fields: &[
                    field("NewThreadId", input::UINT32, output::HEX32, 1),
                    field("OldThreadId", input::UINT32, output::HEX32, 1),
                    field("NewThreadPriority", input::INT8, output::NONE, 1),
                    field("OldThreadPriority", input::INT8, output::NONE, 1),
                    field("PreviousCState", input::UINT8, output::NONE, 1),
                    field("SpareByte", input::INT8, output::NONE, 1),
                    field("OldThreadWaitReason", input::INT8, output::NONE, 1),
                    field("OldThreadWaitMode", input::INT8, output::NONE, 1),
                    field("OldThreadState", input::INT8, output::NONE, 1),
                    field("OldThreadWaitIdealProcessor", input::INT8, output::HEX8, 1),
                    field("NewThreadWaitTime", input::UINT32, output::HEX32, 1),
                    field("Reserved", input::UINT32, output::NONE, 1),
                ],
            },
            Group {
                events: &[(50, "ReadyThread")],
                fields: &[
                    field("TThreadId", input::UINT32, output::HEX32, 1),
                    field("AdjustReason", input::INT8, output::NONE, 1),
                    field("AdjustIncrement", input::INT8, output::NONE, 1),
                    field("Flag", input::INT8, output::NONE, 1),
                    field("Reserved", input::INT8, output::NONE, 1),
                ],
            },
        ],
    },
    Class {
        name: "Image",
        guid: class::IMAGE,
        version: 3,
        groups: &[Group {
            events: &[(10, "Load"), (2, "Unload"), (3, "DCStart"), (4, "DCEnd")],
            fields: &[
                field("ImageBase", input::POINTER, output::NONE, 1),
                field("ImageSize", input::POINTER, output::NONE, 1),
                field("ProcessId", input::UINT32, output::NONE, 1),
                field("ImageChecksum", input::UINT32, output::NONE, 1),
                field("TimeDateStamp", input::UINT32, output::NONE, 1),
                field("SignatureLevel", input::UINT8, output::NONE, 1),
                field("SignatureType", input::UINT8, output::NONE, 1),
                field("Reserved0", input::UINT16, output::NONE, 1),
                field("DefaultBase", input::POINTER, output::NONE, 1),
                field("Reserved1", input::UINT32, output::NONE, 1),
                field("Reserved2", input::UINT32, output::NONE, 1),
                field("Reserved3", input::UINT32, output::NONE, 1),
                field("Reserved4", input::UINT32, output::NONE, 1),
                field("FileName", input::UNICODE_STRING, output::NONE, 1),
            ],
        }],
    },
    Class {
        name: "Image",
        guid: class::IMAGE,
        version: 2,
        groups: &[Group {
            events: &[(10, "Load"), (2, "Unload"), (3, "DCStart"), (4, "DCEnd")],
            fields: &[
                field("ImageBase", input::POINTER, output::NONE, 1),
                field("ImageSize", input::POINTER, output::NONE, 1),
                field("ProcessId", input::UINT32, output::NONE, 1),
                field("ImageChecksum", input::UINT32, output::NONE, 1),
                field("TimeDateStamp", input::UINT32, output::NONE, 1),
                field("Reserved0", input::UINT32, output::NONE, 1),
                field("DefaultBase", input::POINTER, output::NONE, 1),
                field("Reserved1", input::UINT32, output::NONE, 1),
                field("Reserved2", input::UINT32, output::NONE, 1),
                field("Reserved3", input::UINT32, output::NONE, 1),
                field("Reserved4", input::UINT32, output::NONE, 1),
                field("FileName", input::UNICODE_STRING, output::NONE, 1),
            ],
        }],
    },
    Class {
        name: "DiskIo",
        guid: class::DISK_IO,
        version: 3,
        groups: &[
            Group {
                events: &[(10, "Read"), (11, "Write")],
                fields: &[
                    field("DiskNumber", input::UINT32, output::NONE, 1),
                    field("IrpFlags", input::UINT32, output::HEX32, 1),
                    field("TransferSize", input::UINT32, output::NONE, 1),
                    field("Reserved", input::UINT32, output::NONE, 1),
                    field("ByteOffset", input::INT64, output::NONE, 1),
                    field("FileObject", input::POINTER, output::NONE, 1),
                    field("Irp", input::POINTER, output::NONE, 1),
                    field("HighResResponseTime", input::UINT64, output::NONE, 1),
                    field("IssuingThreadId", input::UINT32, output::NONE, 1),
                ],
            },
            Group {
                events: &[(12, "ReadInit"), (13, "WriteInit"), (15, "FlushInit")],
                fields: &[
                    field("Irp", input::POINTER, output::NONE, 1),
                    field("IssuingThreadId", input::UINT32, output::NONE, 1),
                ],
            },
            Group {
                events: &[(14, "FlushBuffers")],
                fields: &[
                    field("DiskNumber", input::UINT32, output::NONE, 1),
                    field("IrpFlags", input::UINT32, output::HEX32, 1),
                    field("HighResResponseTime", input::UINT64, output::NONE, 1),
                    field("Irp", input::POINTER, output::NONE, 1),
                    field("IssuingThreadId", input::UINT32, output::NONE, 1),
                ],
            },
        ],
    },
    Class {
        name: "DiskIo",
        guid: class::DISK_IO,
        version: 2,
        groups: &[
            Group {
                events: &[(10, "Read"), (11, "Write")],
                fields: &[
                    field("DiskNumber", input::UINT32, output::NONE, 1),
                    field("IrpFlags", input::UINT32, output::HEX32, 1),
                    field("TransferSize", input::UINT32, output::NONE, 1),
                    field("Reserved", input::UINT32, output::NONE, 1),
                    field("ByteOffset", input::INT64, output::NONE, 1),
                    field("FileObject", input::POINTER, output::NONE, 1),
                    field("Irp", input::POINTER, output::NONE, 1),
                    field("HighResResponseTime", input::UINT64, output::NONE, 1),
                    field("IssuingThreadId", input::UINT32, output::NONE, 1),
                ],
            },
            Group {
                events: &[(12, "ReadInit"), (13, "WriteInit"), (15, "FlushInit")],
                fields: &[
                    field("Irp", input::POINTER, output::NONE, 1),
                    field("IssuingThreadId", input::UINT32, output::NONE, 1),
                ],
            },
            Group {
                events: &[(14, "FlushBuffers")],
                fields: &[
                    field("DiskNumber", input::UINT32, output::NONE, 1),
                    field("IrpFlags", input::UINT32, output::HEX32, 1),
                    field("HighResResponseTime", input::UINT64, output::NONE, 1),
                    field("Irp", input::POINTER, output::NONE, 1),
                    field("IssuingThreadId", input::UINT32, output::NONE, 1),
                ],
            },
        ],
    },
    Class {
        name: "FileIo",
        guid: class::FILE_IO,
        version: 3,
        groups: &[
            Group {
                events: &[(64, "Create")],
                fields: &[
                    field("IrpPtr", input::POINTER, output::NONE, 1),
                    field("FileObject", input::POINTER, output::NONE, 1),
                    field("TTID", input::UINT32, output::NONE, 1),
                    field("CreateOptions", input::UINT32, output::NONE, 1),
                    field("FileAttributes", input::UINT32, output::NONE, 1),
                    field("ShareAccess", input::UINT32, output::NONE, 1),
                    field("OpenPath", input::UNICODE_STRING, output::NONE, 1),
                ],
            },
            Group {
                events: &[(67, "Read"), (68, "Write")],
                fields: &[
                    field("Offset", input::UINT64, output::NONE, 1),
                    field("IrpPtr", input::POINTER, output::NONE, 1),
                    field("FileObject", input::POINTER, output::NONE, 1),
                    field("FileKey", input::POINTER, output::NONE, 1),
                    field("TTID", input::UINT32, output::NONE, 1),
                    field("IoSize", input::UINT32, output::NONE, 1),
                    field("IoFlags", input::UINT32, output::NONE, 1),
                ],
            },
            Group {
                events: &[(65, "Cleanup"), (66, "Close"), (73, "Flush")],
                fields: &[
                    field("IrpPtr", input::POINTER, output::NONE, 1),
                    field("FileObject", input::POINTER, output::NONE, 1),
                    field("FileKey", input::POINTER, output::NONE, 1),
                    field("TTID", input::UINT32, output::NONE, 1),
                ],
            },
            Group {
                events: &[
                    (69, "SetInfo"),
                    (70, "Delete"),
                    (71, "Rename"),
                    (74, "QueryInfo"),
                    (75, "FSControl"),
                ],
                fields: &[
                    field("IrpPtr", input::POINTER, output::NONE, 1),
                    field("FileObject", input::POINTER, output::NONE, 1),
                    field("FileKey", input::POINTER, output::NONE, 1),
                    field("ExtraInfo", input::POINTER, output::NONE, 1),
                    field("TTID", input::UINT32, output::NONE, 1),
                    field("InfoClass", input::UINT32, output::NONE, 1),
                ],
            },
            Group {
                events: &[(72, "DirEnum"), (77, "DirNotify")],
                fields: &[
                    field("IrpPtr", input::POINTER, output::NONE, 1),
                    field("FileObject", input::POINTER, output::NONE, 1),
                    field("FileKey", input::POINTER, output::NONE, 1),
                    field("TTID", input::UINT32, output::NONE, 1),
                    field("Length", input::UINT32, output::NONE, 1),
                    field("InfoClass", input::UINT32, output::NONE, 1),
                    field("FileIndex", input::UINT32, output::NONE, 1),
                    field("FileName", input::UNICODE_STRING, output::NONE, 1),
                ],
            },
            Group {
                events: &[(76, "OperationEnd")],
                fields: &[
                    field("IrpPtr", input::POINTER, output::NONE, 1),
                    field("ExtraInfo", input::POINTER, output::NONE, 1),
                    field("NtStatus", input::UINT32, output::NONE, 1),
                ],
            },
        ],
    },
    Class {
        name: "FileIo",
        guid: class::FILE_IO,
        version: 2,
        groups: &[
            Group {
                events: &[
                    (0, "Name"),
                    (32, "FileCreate"),
                    (35, "FileDelete"),
                    (36, "FileRundown"),
                ],
                fields: &[
                    field("FileObject", input::POINTER, output::NONE, 1),
                    field("FileName", input::UNICODE_STRING, output::NONE, 1),
                ],
            },
            Group {
                events: &[(64, "Create")],
                fields: &[
                    field("IrpPtr", input::POINTER, output::NONE, 1),
                    field("TTID", input::POINTER, output::NONE, 1),
                    field("FileObject", input::POINTER, output::NONE, 1),
                    field("CreateOptions", input::UINT32, output::NONE, 1),
                    field("FileAttributes", input::UINT32, output::NONE, 1),
                    field("ShareAccess", input::UINT32, output::NONE, 1),
                    field("OpenPath", input::UNICODE_STRING, output::NONE, 1),
                ],
            },
            Group {
                events: &[(67, "Read"), (68, "Write")],
                fields: &[
                    field("Offset", input::UINT64, output::NONE, 1),
                    field("IrpPtr", input::POINTER, output::NONE, 1),
                    field("TTID", input::POINTER, output::NONE, 1),
                    field("FileObject", input::POINTER, output::NONE, 1),
                    field("FileKey", input::POINTER, output::NONE, 1),
                    field("IoSize", input::UINT32, output::NONE, 1),
                    field("IoFlags", input::UINT32, output::NONE, 1),
                ],
            },
            Group {
                events: &[(65, "Cleanup"), (66, "Close"), (73, "Flush")],
                fields: &[
                    field("IrpPtr", input::POINTER, output::NONE, 1),
                    field("TTID", input::POINTER, output::NONE, 1),
                    field("FileObject", input::POINTER, output::NONE, 1),
                    field("FileKey", input::POINTER, output::NONE, 1),
                ],
            },
            Group {
                events: &[
                    (69, "SetInfo"),
                    (70, "Delete"),
                    (71, "Rename"),
                    (74, "QueryInfo"),
                    (75, "FSControl"),
                ],
                fields: &[
                    field("IrpPtr", input::POINTER, output::NONE, 1),
                    field("TTID", input::POINTER, output::NONE, 1),
                    field("FileObject", input::POINTER, output::NONE, 1),
                    field("FileKey", input::POINTER, output::NONE, 1),
                    field("ExtraInfo", input::POINTER, output::NONE, 1),
                    field("InfoClass", input::UINT32, output::NONE, 1),
                ],
            },
            Group {
                events: &[(72, "DirEnum"), (77, "DirNotify")],
                fields: &[
                    field("IrpPtr", input::POINTER, output::NONE, 1),
                    field("TTID", input::POINTER, output::NONE, 1),
                    field("FileObject", input::POINTER, output::NONE, 1),
                    field("FileKey", input::POINTER, output::NONE, 1),
                    field("Length", input::UINT32, output::NONE, 1),
                    field("InfoClass", input::UINT32, output::NONE, 1),
                    field("FileIndex", input::UINT32, output::NONE, 1),
                    field("FileName", input::UNICODE_STRING, output::NONE, 1),
                ],
            },
            Group {
                events: &[(76, "OperationEnd")],
                fields: &[
                    field("IrpPtr", input::POINTER, output::NONE, 1),
                    field("ExtraInfo", input::POINTER, output::NONE, 1),
                    field("NtStatus", input::UINT32, output::NONE, 1),
                ],
            },
        ],
    },
    Class {
        name: "PageFault_V2",
        guid: class::PAGE_FAULT,
        version: 2,
        groups: &[
            Group {
                events: &[
                    (10, "TransitionFault"),
                    (11, "DemandZeroFault"),
                    (12, "CopyOnWrite"),
                    (13, "GuardPageFault"),
                    (14, "HardPageFault"),
                    (15, "AccessViolation"),
                ],
                fields: &[
                    field("VirtualAddress", input::POINTER, output::NONE, 1),
                    field("ProgramCounter", input::POINTER, output::NONE, 1),
                ],
            },
            Group {
                events: &[(32, "HardFault")],
                fields: &[
                    field("InitialTime", input::UINT64, output::ETW_TIME, 1),
                    field("ReadOffset", input::UINT64, output::HEX64, 1),
                    field("VirtualAddress", input::POINTER, output::NONE, 1),
                    field("FileObject", input::POINTER, output::NONE, 1),
                    field("TThreadId", input::UINT32, output::HEX32, 1),
                    field("ByteCount", input::UINT32, output::NONE, 1),
                ],
            },
            Group {
                events: &[(98, "VirtualAlloc"), (99, "VirtualFree")],
                fields: &[
                    field("BaseAddress", input::POINTER, output::NONE, 1),
                    field("RegionSize", input::SIZE_T, output::NONE, 1),
                    field("ProcessId", input::UINT32, output::NONE, 1),
                    field("Flags", input::UINT32, output::HEX32, 1),
                ],
            },
            Group {
                events: &[(105, "ImageLoadBacked")],
                fields: &[
                    field("FileObject", input::POINTER, output::NONE, 1),
                    field("DeviceChar", input::UINT32, output::HEX32, 1),
                    field("FileChar", input::UINT16, output::HEX16, 1),
                    field("LoadFlags", input::UINT16, output::HEX16, 1),
                ],
            },
        ],
    },
    Class {
        name: "TcpIp",
        guid: class::TCP_IP,
        version: 2,
        groups: &[
            Group {
                events: &[
                    (11, "RecvIPV4"),
                    (13, "DisconnectIPV4"),
                    (14, "RetransmitIPV4"),
                    (16, "ReconnectIPV4"),
                    (18, "TCPCopyIPV4"),
                ],
                fields: &[
                    field("PID", input::UINT32, output::NONE, 1),
                    field("size", input::UINT32, output::NONE, 1),
                    field("daddr", input::UINT32, output::IPV4, 1),
                    field("saddr", input::UINT32, output::IPV4, 1),
                    field("dport", input::UINT16, output::PORT, 1),
                    field("sport", input::UINT16, output::PORT, 1),
                    field("seqnum", input::UINT32, output::NONE, 1),
                    field("connid", input::UINT32, output::NONE, 1),
                ],
            },
            Group {
                events: &[(12, "ConnectIPV4"), (15, "AcceptIPV4")],
                fields: &[
                    field("PID", input::UINT32, output::NONE, 1),
                    field("size", input::UINT32, output::NONE, 1),
                    field("daddr", input::UINT32, output::IPV4, 1),
                    field("saddr", input::UINT32, output::IPV4, 1),
                    field("dport", input::UINT16, output::PORT, 1),
                    field("sport", input::UINT16, output::PORT, 1),
                    field("mss", input::UINT16, output::NONE, 1),
                    field("sackopt", input::UINT16, output::NONE, 1),
                    field("tsopt", input::UINT16, output::NONE, 1),
                    field("wsopt", input::UINT16, output::NONE, 1),
                    field("rcvwin", input::UINT32, output::NONE, 1),
                    field("rcvwinscale", input::INT16, output::NONE, 1),
                    field("sndwinscale", input::INT16, output::NONE, 1),
                    field("seqnum", input::UINT32, output::NONE, 1),
                    field("connid", input::UINT32, output::NONE, 1),
                ],
            },
            Group {
                events: &[(10, "SendIPV4")],
                fields: &[
                    field("PID", input::UINT32, output::NONE, 1),
                    field("size", input::UINT32, output::NONE, 1),
                    field("daddr", input::UINT32, output::IPV4, 1),
                    field("saddr", input::UINT32, output::IPV4, 1),
                    field("dport", input::UINT16, output::PORT, 1),
                    field("sport", input::UINT16, output::PORT, 1),
                    field("startime", input::UINT32, output::NONE, 1),
                    field("endtime", input::UINT32, output::NONE, 1),
                    field("seqnum", input::UINT32, output::NONE, 1),
                    field("connid", input::UINT32, output::NONE, 1),
                ],
            },
            Group {
                events: &[
                    (27, "RecvIPV6"),
                    (29, "DisconnectIPV6"),
                    (30, "RetransmitIPV6"),
                    (32, "ReconnectIPV6"),
                    (34, "TCPCopyIPV6"),
                ],
                fields: &[
                    field("PID", input::UINT32, output::NONE, 1),
                    field("size", input::UINT32, output::NONE, 1),
                    field("daddr", input::BINARY, output::IPV6, 16),
                    field("saddr", input::BINARY, output::IPV6, 16),
                    field("dport", input::UINT16, output::PORT, 1),
                    field("sport", input::UINT16, output::PORT, 1),
                    field("seqnum", input::UINT32, output::NONE, 1),
                    field("connid", input::UINT32, output::NONE, 1),
                ],
            },
            Group {
                events: &[(28, "ConnectIPV6"), (31, "AcceptIPV6")],
                fields: &[
                    field("PID", input::UINT32, output::NONE, 1),
                    field("size", input::UINT32, output::NONE, 1),
                    field("daddr", input::BINARY, output::IPV6, 16),
                    field("saddr", input::BINARY, output::IPV6, 16),
                    field("dport", input::UINT16, output::PORT, 1),
                    field("sport", input::UINT16, output::PORT, 1),
                    field("mss", input::UINT16, output::NONE, 1),
                    field("sackopt", input::UINT16, output::NONE, 1),
                    field("tsopt", input::UINT16, output::NONE, 1),
                    field("wsopt", input::UINT16, output::NONE, 1),
                    field("rcvwin", input::UINT32, output::NONE, 1),
                    field("rcvwinscale", input::INT16, output::NONE, 1),
                    field("sndwinscale", input::INT16, output::NONE, 1),
                    field("seqnum", input::UINT32, output::NONE, 1),
                    field("connid", input::UINT32, output::NONE, 1),
                ],
            },
            Group {
                events: &[(26, "SendIPV6")],
                fields: &[
                    field("PID", input::UINT32, output::NONE, 1),
                    field("size", input::UINT32, output::NONE, 1),
                    field("daddr", input::BINARY, output::IPV6, 16),
                    field("saddr", input::BINARY, output::IPV6, 16),
                    field("dport", input::UINT16, output::PORT, 1),
                    field("sport", input::UINT16, output::PORT, 1),
                    field("startime", input::UINT32, output::NONE, 1),
                    field("endtime", input::UINT32, output::NONE, 1),
                    field("seqnum", input::UINT32, output::NONE, 1),
                    field("connid", input::UINT32, output::NONE, 1),
                ],
            },
            Group {
                events: &[(17, "Fail")],
                fields: &[
                    field("Proto", input::UINT16, output::NONE, 1),
                    field("FailureCode", input::UINT16, output::NONE, 1),
                ],
            },
        ],
    },
    Class {
        name: "UdpIp",
        guid: class::UDP_IP,
        version: 2,
        groups: &[
            Group {
                events: &[(10, "SendIPV4"), (11, "RecvIPV4")],
                fields: &[
                    field("PID", input::UINT32, output::NONE, 1),
                    field("size", input::UINT32, output::NONE, 1),
                    field("daddr", input::UINT32, output::IPV4, 1),
                    field("saddr", input::UINT32, output::IPV4, 1),
                    field("dport", input::UINT16, output::PORT, 1),
                    field("sport", input::UINT16, output::PORT, 1),
                    field("seqnum", input::UINT32, output::NONE, 1),
                    field("connid", input::UINT32, output::NONE, 1),
                ],
            },
            Group {
                events: &[(26, "SendIPV6"), (27, "RecvIPV6")],
                fields: &[
                    field("PID", input::UINT32, output::NONE, 1),
                    field("size", input::UINT32, output::NONE, 1),
                    field("daddr", input::BINARY, output::IPV6, 16),
                    field("saddr", input::BINARY, output::IPV6, 16),
                    field("dport", input::UINT16, output::PORT, 1),
                    field("sport", input::UINT16, output::PORT, 1),
                    field("seqnum", input::UINT32, output::NONE, 1),
                    field("connid", input::UINT32, output::NONE, 1),
                ],
            },
            Group {
                events: &[(17, "Fail")],
                fields: &[
                    field("Proto", input::UINT16, output::NONE, 1),
                    field("FailureCode", input::UINT16, output::NONE, 1),
                ],
            },
        ],
    },
    Class {
        name: "PerfInfo",
        guid: class::PERF_INFO,
        version: 2,
        groups: &[
            Group {
                events: &[(46, "SampleProfile")],
                fields: &[
                    field("InstructionPointer", input::POINTER, output::NONE, 1),
                    field("ThreadId", input::UINT32, output::NONE, 1),
                    field("Count", input::UINT32, output::NONE, 1),
                ],
            },
            Group {
                events: &[(51, "SysClEnter")],
                fields: &[field("SysCallAddress", input::POINTER, output::NONE, 1)],
            },
            Group {
                events: &[(52, "SysClExit")],
                fields: &[field("SysCallNtStatus", input::UINT32, output::HEX32, 1)],
            },
            Group {
                events: &[(66, "ThreadDPC"), (68, "DPC"), (69, "TimerDPC")],
                fields: &[
                    field("InitialTime", input::UINT64, output::ETW_TIME, 1),
                    field("Routine", input::POINTER, output::NONE, 1),
                ],
            },
            Group {
                events: &[(67, "ISR")],
                fields: &[
                    field("InitialTime", input::UINT64, output::ETW_TIME, 1),
                    field("Routine", input::POINTER, output::NONE, 1),
                    field("ReturnValue", input::UINT8, output::NONE, 1),
                    field("Vector", input::UINT8, output::NONE, 1),
                    field("Reserved", input::UINT16, output::NONE, 1),
                ],
            },
        ],
    },
    Class {
        name: "Registry",
        guid: class::REGISTRY,
        version: 2,
        groups: &[Group {
            events: &[
                (10, "Create"),
                (11, "Open"),
                (12, "Delete"),
                (13, "Query"),
                (14, "SetValue"),
                (15, "DeleteValue"),
                (16, "QueryValue"),
                (17, "EnumerateKey"),
                (18, "EnumerateValueKey"),
                (19, "QueryMultipleValue"),
                (20, "SetInformation"),
                (21, "Flush"),
                (22, "KCBCreate"),
                (23, "KCBDelete"),
                (24, "KCBRundownBegin"),
                (25, "KCBRundownEnd"),
                (26, "Virtualize"),
                (27, "Close"),
            ],
            fields: &[
                field("InitialTime", input::INT64, output::NONE, 1),
                field("Status", input::UINT32, output::HEX32, 1),
                field("Index", input::UINT32, output::NONE, 1),
                field("KeyHandle", input::POINTER, output::NONE, 1),
                field("KeyName", input::UNICODE_STRING, output::NONE, 1),
            ],
        }],
    },
    Class {
        name: "SystemConfig",
        guid: class::CONFIG,
        version: 3,
        groups: &[Group {
            events: &[(10, "CPU")],
            fields: &[
                field("MHz", input::UINT32, output::NONE, 1),
                field("NumberOfProcessors", input::UINT32, output::NONE, 1),
                field("MemSize", input::UINT32, output::NONE, 1),
                field("PageSize", input::UINT32, output::NONE, 1),
                field("AllocationGranularity", input::UINT32, output::NONE, 1),
                field("ComputerName", input::UNICODE_CHAR, output::STRING, 256),
                field("DomainName", input::UNICODE_CHAR, output::STRING, 134),
                field("HyperThreadingFlag", input::POINTER, output::NONE, 1),
                field("HighestUserAddress", input::POINTER, output::NONE, 1),
                field("ProcessorArchitecture", input::UINT16, output::NONE, 1),
                field("ProcessorLevel", input::UINT16, output::NONE, 1),
                field("ProcessorRevision", input::UINT16, output::NONE, 1),
                field("PaeEnabled", input::UINT8, output::NONE, 1),
                field("NxEnabled", input::UINT8, output::NONE, 1),
                field("MemorySpeed", input::UINT32, output::NONE, 1),
            ],
        }],
    },
    Class {
        name: "SystemConfig",
        guid: class::CONFIG,
        version: 2,
        groups: &[
            Group {
                events: &[(10, "CPU")],
                fields: &[
                    field("MHz", input::UINT32, output::NONE, 1),
                    field("NumberOfProcessors", input::UINT32, output::NONE, 1),
                    field("MemSize", input::UINT32, output::NONE, 1),
                    field("PageSize", input::UINT32, output::NONE, 1),
                    field("AllocationGranularity", input::UINT32, output::NONE, 1),
                    field("ComputerName", input::UNICODE_CHAR, output::STRING, 256),
                    field("DomainName", input::UNICODE_CHAR, output::STRING, 132),
                    field("HyperThreadingFlag", input::POINTER, output::NONE, 1),
                ],
            },
            Group {
                events: &[(12, "LogDisk")],
                fields: &[
                    field("StartOffset", input::UINT64, output::NONE, 1),
                    field("PartitionSize", input::UINT64, output::NONE, 1),
                    field("DiskNumber", input::UINT32, output::NONE, 1),
                    field("Size", input::UINT32, output::NONE, 1),
                    field("DriveType", input::UINT32, output::NONE, 1),
                    field("DriveLetterString", input::UNICODE_CHAR, output::STRING, 4),
                    field("Pad1", input::UINT32, output::NONE, 1),
                    field("PartitionNumber", input::UINT32, output::NONE, 1),
                    field("SectorsPerCluster", input::UINT32, output::NONE, 1),
                    field("BytesPerSector", input::UINT32, output::NONE, 1),
                    field("Pad2", input::UINT32, output::NONE, 1),
                    field("NumberOfFreeClusters", input::INT64, output::NONE, 1),
                    field("TotalNumberOfClusters", input::INT64, output::NONE, 1),
                    field("FileSystem", input::UNICODE_CHAR, output::STRING, 16),
                    field("VolumeExt", input::UINT32, output::NONE, 1),
                    field("Pad3", input::UINT32, output::NONE, 1),
                ],
            },
            Group {
                events: &[(11, "PhyDisk")],
                fields: &[
                    field("DiskNumber", input::UINT32, output::NONE, 1),
                    field("BytesPerSector", input::UINT32, output::NONE, 1),
                    field("SectorsPerTrack", input::UINT32, output::NONE, 1),
                    field("TracksPerCylinder", input::UINT32, output::NONE, 1),
                    field("Cylinders", input::UINT64, output::NONE, 1),
                    field("SCSIPort", input::UINT32, output::NONE, 1),
                    field("SCSIPath", input::UINT32, output::NONE, 1),
                    field("SCSITarget", input::UINT32, output::NONE, 1),
                    field("SCSILun", input::UINT32, output::NONE, 1),
                    field("Manufacturer", input::UNICODE_CHAR, output::STRING, 256),
                    field("PartitionCount", input::UINT32, output::NONE, 1),
                    field("WriteCacheEnabled", input::UINT8, output::NONE, 1),
                    field("Pad", input::UINT8, output::NONE, 1),
                    field("BootDriveLetter", input::UNICODE_CHAR, output::STRING, 3),
                    field("Spare", input::UNICODE_CHAR, output::STRING, 2),
                ],
            },
        ],
    },
    Class {
        name: "ALPC",
        guid: class::ALPC,
        version: 2,
        groups: &[
            Group {
                events: &[(33, "ALPC-Send-Message")],
                fields: &[field("MessageID", input::UINT32, output::NONE, 1)],
            },
            Group {
                events: &[(34, "ALPC-Receive-Message")],
                fields: &[field("MessageID", input::UINT32, output::NONE, 1)],
            },
            Group {
                events: &[(35, "ALPC-Wait-For-Reply")],
                fields: &[field("MessageID", input::UINT32, output::NONE, 1)],
            },
            Group {
                events: &[(36, "ALPC-Wait-For-New-Message")],
                fields: &[
                    field("IsServerPort", input::UINT32, output::NONE, 1),
                    field("PortName", input::ANSI_STRING, output::NONE, 1),
                ],
            },
            Group {
                events: &[(37, "ALPC-Unwait")],
                fields: &[field("Status", input::UINT32, output::NONE, 1)],
            },
        ],
    },
    Class {
        name: "SplitIo",
        guid: class::SPLIT_IO,
        version: 2,
        groups: &[Group {
            events: &[(32, "VolMgr")],
            fields: &[
                field("ParentIrp", input::POINTER, output::NONE, 1),
                field("ChildIrp", input::POINTER, output::NONE, 1),
            ],
        }],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes() {
        let (class, group, name) = find(&class::THREAD, 2, 36).unwrap();
        assert_eq!((class.name, name), ("Thread", "CSwitch"));
        assert_eq!(group.fields[0].name, "NewThreadId");
        assert!(find(&class::THREAD, 1, 36).is_none());
        for class in &CLASSES {
            let mut seen = [false; 256];
            for (kind, name) in class.groups.iter().flat_map(|one| one.events) {
                assert!(
                    !core::mem::replace(&mut seen[*kind as usize], true),
                    "{name}"
                );
            }
        }
    }
}
