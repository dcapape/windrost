//! The events of the kernel, whose classes are in `comun::mof`.

use crate::Guid;
use crate::schema::{Amount, Descriptor, Property, Schema, source};
use comun::mof::{self, class, input};
use comun::trace::SYSTEM_CONTROL;

/// How each one names it: the class that all of them come from, and the provider.
const CLASS: &str = "MSNT_SystemTrace";
pub const PROVIDER: &str = "Windows Kernel Trace";

/// `event` has the class where the others have the provider.
pub fn schema(event: &Guid, descriptor: Descriptor) -> Option<Schema> {
    // The first one of a file, whose version is that of the file.
    let version = match *event == class::EVENT_TRACE {
        true => 2,
        false => descriptor.version,
    };
    let (class, group, name) = mof::find(event, version, descriptor.opcode)?;
    // As its children are called, without the end: `Process_V2`, `EventTrace_Header`.
    let task = match class.name {
        "EventTraceEvent" => "EventTrace",
        name => name.trim_end_matches("_V2"),
    };
    let property = |field: &mof::Field| {
        let mut one = Property::value(field.name, field.input, field.output);
        match (field.count, field.input) {
            (1, _) => {}
            (size, input::BINARY) => one.length = Amount::Fixed(size),
            (count, _) => one.count = Amount::Fixed(count),
        }
        one
    };
    Some(Schema {
        provider: SYSTEM_CONTROL,
        event: *event,
        descriptor,
        source: source::CLASS,
        provider_name: Some(CLASS.into()),
        task: Some(task.into()),
        opcode: Some(name.into()),
        properties: group.fields.iter().map(property).collect(),
        top: group.fields.len(),
        ..Schema::default()
    })
}

/// What can be asked of `EnableFlags`, as the class says.
pub const FLAGS: [(u64, &str); 23] = [
    (0x1, "EVENT_TRACE_FLAG_PROCESS"),
    (0x2, "EVENT_TRACE_FLAG_THREAD"),
    (0x4, "EVENT_TRACE_FLAG_IMAGE_LOAD"),
    (0x8, "EVENT_TRACE_FLAG_PROCESS_COUNTERS"),
    (0x10, "EVENT_TRACE_FLAG_CSWITCH"),
    (0x20, "EVENT_TRACE_FLAG_DPC"),
    (0x40, "EVENT_TRACE_FLAG_INTERRUPT"),
    (0x80, "EVENT_TRACE_FLAG_SYSTEMCALL"),
    (0x100, "EVENT_TRACE_FLAG_DISK_IO"),
    (0x200, "EVENT_TRACE_FLAG_DISK_FILE_IO"),
    (0x400, "EVENT_TRACE_FLAG_DISK_IO_INIT"),
    (0x800, "EVENT_TRACE_FLAG_DISPATCHER"),
    (0x1000, "EVENT_TRACE_FLAG_MEMORY_PAGE_FAULTS"),
    (0x2000, "EVENT_TRACE_FLAG_MEMORY_HARD_FAULTS"),
    (0x4000, "EVENT_TRACE_FLAG_VIRTUAL_ALLOC"),
    (0x1_0000, "EVENT_TRACE_FLAG_NETWORK_TCPIP"),
    (0x2_0000, "EVENT_TRACE_FLAG_REGISTRY"),
    (0x10_0000, "EVENT_TRACE_FLAG_ALPC"),
    (0x20_0000, "EVENT_TRACE_FLAG_SPLIT_IO"),
    (0x80_0000, "EVENT_TRACE_FLAG_DRIVER"),
    (0x100_0000, "EVENT_TRACE_FLAG_PROFILE"),
    (0x200_0000, "EVENT_TRACE_FLAG_FILE_IO"),
    (0x400_0000, "EVENT_TRACE_FLAG_FILE_IO_INIT"),
];
