# `ntdll` functions that do no real work

`ntdll.dll` exports all the functions in Wine's list that exist in 64-bit Windows, so that a program
that asks for any of them can start. Most of them work. This page lists those that do not: they
always give the same answer, because windrost lacks what they are about.

- [What they answer](#what-they-answer)
- [They say it went well, but do nothing](#they-say-it-went-well-but-do-nothing)
- [They return an error](#they-return-an-error)
- [They return nothing, or zero](#they-return-nothing-or-zero)
- [They work in part](#they-work-in-part)
- [They are not exported](#they-are-not-exported)
- [Where they are in the code](#where-they-are-in-the-code)

Each `Nt` function also has its `Zw` name, which is the same function and is not listed.

## What they answer

| Name in this page | Value | Meaning |
|---|---|---|
| Not supported | `0xC00000BB` | `STATUS_NOT_SUPPORTED`. The usual one |
| Not implemented | `0xC0000002` | `STATUS_NOT_IMPLEMENTED` |
| Name not found | `0xC0000034` | `STATUS_OBJECT_NAME_NOT_FOUND` |
| Invalid request | `0xC0000010` | `STATUS_INVALID_DEVICE_REQUEST` |
| Not found | `0xC0000225` | `STATUS_NOT_FOUND` |

## They say it went well, but do nothing

**Take care with these**: a program cannot tell that nothing has been done.

| Functions | What really happens |
|---|---|
| `NtFlushInstructionCache` | Nothing is needed: x64 processors see the changes in the code |
| `WinSqmStartSession`, `WinSqmEndSession`, `WinSqmIncrementDWORD`, `WinSqmSetIfMaxDWORD`, `WinSqmSetDWORD`, `WinSqmIsOptedIn` | Usage data for Microsoft: it is not collected |
| `AlpcAdjustCompletionListConcurrencyCount`, `AlpcRundownCompletionList` | Nothing reaches the list of a port until the program asks for it, so there is nothing to limit or to wait for |

## They return an error

### `csrss`

windrost does not have the `csrss` process.

- Not supported: `CsrClientCallServer`, `CsrClientConnectToServer`, `CsrClientThreadConnect`,
  `CsrIdentifyAlertableThread`, `CsrNewThread` and `CsrSetPriorityClass`.

### Processes and threads

All of them are not supported.

- `NtSetLdtEntries`.
- Of the ALPC ports, `NtAlpcCreateResourceReserve`, `NtAlpcDeleteResourceReserve` and
  `NtAlpcImpersonateClientContainerOfPort`.

### Memory and heap

All of them are not supported.

- `NtManagePartition`.
- Memory that is not erased on shutdown: `RtlGetNonVolatileToken`, because no memory here is of that
  kind, and `RtlFreeNonVolatileToken`. The others do write to memory what is in the caches.

### Files

- Invalid request, as in any volume without disk quotas: `NtQueryQuotaInformationFile`,
  `NtSetQuotaInformationFile`.

### 32-bit programs

They run with this same library (see [what works](compatibility.md#32-bit-programs)), and there is no redirection of
files. What 64-bit programs use to look into them is missing:

- Not supported: `RtlQueueApcWow64Thread`, `RtlWow64GetCpuAreaInfo`, `RtlWow64GetCurrentCpuArea`,
  `RtlWow64GetThreadContext`, `RtlWow64GetThreadSelectorEntry`, `RtlWow64SetThreadContext`,
  `RtlWow64SuspendThread`.
- Not implemented: `RtlWow64EnableFsRedirection`, `RtlWow64EnableFsRedirectionEx`.

### System, languages and traces

- Not supported:
  - `RtlRaiseCustomSystemEventTrigger`, which wakes the background tasks of Windows packages.
  - The language tables of Windows, which are not in files here: `NtInitializeNlsFiles`, `RtlGetLocaleFileMappingAddress`.
  - `NtConvertBetweenAuxiliaryCounterAndPerformanceCounter`.
- Not implemented: `NtQuerySystemEnvironmentValue`, which is for the firmware of the computers with ARC.
- Name not found: `NtQueryLicenseValue`.
- Not found, because the program does not come in a Windows package: `RtlQueryPackageIdentity`,
  `RtlQueryPackageIdentityEx`.

### DLLs and resources

- Not supported: `LdrSetAppCompatDllRedirectionCallback`.

### Property sets and ranges

Not supported: `RtlClosePropertySet`, `RtlCreatePropertySet`, `RtlEnumerateProperties`,
`RtlFlushPropertySet`, `RtlQueryProperties`, `RtlQueryPropertyNames`,
`RtlQueryPropertySet`, `RtlSetProperties`, `RtlSetPropertyClassId`, `RtlSetPropertyNames`,
`RtlSetPropertySetClassId`.

## They return nothing, or zero

| Functions | Why |
|---|---|
| `CsrAllocateCapturePointer`, `CsrClientMaxMessage`, `CsrClientSendMessage`, `CsrpProcessCallbackRequest` | There is no `csrss` to send messages to |
| `RtlIsEcCode`, `RtlOpenCrossProcessEmulatorWorkConnection`, `RtlWow64PopAllCrossProcessWorkFromWorkList`, `RtlWow64PopCrossProcessWorkFromFreeList`, `RtlWow64PushCrossProcessWorkOntoFreeList`, `RtlWow64PushCrossProcessWorkOntoWorkList`, `RtlWow64RequestCrossProcessHeavyFlush`, `RtlWow64GetSharedInfoProcess` | No other processor is imitated |
| `LdrInitShimEngineDynamic` | There is no engine for old programs. It returns `FALSE`, not a status |
| `RtlDebugPrintTimes`, `DbgPrompt` | There is no debugger |
| `RtlFreeActivationContextStack`, `RtlFreeThreadActivationContextStack`, `RtlResetRtlTranslations`, `RtlSetUnicodeCallouts`, `LdrSetDllManifestProber` | They return nothing, and here they have nothing to do |
| `RtlGetReturnAddressHijackTarget`, `RtlNormalizeSecurityDescriptor` | There is nothing to return or to change |

`RtlOsDeploymentState` always returns 1, a standard installation.

## They work in part

- **`NtQueryObject`** counts the objects of a type that some program has open, but not the most there have
  been. Of the keys of the registry, it only knows those of the program that asks.
- **Extended attributes** (`NtQueryEaFile`, `NtSetEaFile`) are only kept by NTFS: in FAT32 and in the
  folders of another computer the answer is `STATUS_EAS_NOT_SUPPORTED`. The lists of files do not say
  how much they take.
- **`NtSetVolumeInformationFile`** only changes the name of the volume.
- **`NtCreateProcess`** and **`NtCreateProcessEx`** without a program copy their parent (`fork`), and the
  copy has no threads. Its memory is copied at once, not as it changes. As in Windows, it only has the
  handles that can be inherited.
- **Memory with conditions** (`NtAllocateVirtualMemoryEx`, `NtMapViewOfSectionEx`, `NtCreateSectionEx`):
  the addresses, the alignment and the node can be chosen. Partitions, pages of the program and
  attributes are not supported.
- **`NtQueueApcThreadEx2`** only gives the context of what it interrupts to threads of the same program.
- **`NtSetSystemInformation`** changes the time and how fast it goes. For the disk cache, the priority of
  the program in front and the lists of memory it asks for the privilege, and then says that it is not
  supported.
- **`NtSystemDebugControl`** always says that the machine did not start with a debugger.
- **`NtSetDefaultLocale`** only notes the number, as in Windows: any is accepted, that of the user does not
  change the formats, and that of the system counts for the programs opened later.
  `NtSetDefaultUILanguage` ignores the languages that do not exist.
- **`NtWorkerFactoryWorkerReady`** never finds the object that it needs: `ntdll` makes the threads of the
  pool, and there is no function to create one.
- **`DbgPrint`** and the like only write when the program is being debugged.
- **`NtCreateDebugObject`** and the debuggers do not get where the debug information of a DLL is. When a
  program that starts suspended is debugged, it is announced before it is resumed.
- **`RtlQueryProcessDebugInformation`** gives the modules, the heaps and their blocks. The lists of tags,
  back traces and critical sections are empty.
- **`NtLoadKeyEx`** only hangs files that are written back later, and for every program.
- **`NtSetInformationKey`** only changes the date.
- **Profiles** (`NtCreateProfile` and the like) only count time, a hundred times a second at most, and
  only of programs. The counters reach the memory of the program when it is stopped.
- **`NtCompareTokens`** compares the user, the groups and the integrity level, which is all that they
  have here.
- **`NtCallbackReturn`** always says that there is no call to return from: the kernel does not call
  `user32`.
- **Memory streams** (`RtlInitMemoryStream` and the like) can only be read, and have the form that public
  headers give, because Microsoft does not document them.
- **`NtApphelpCacheControl`** answers as an empty compatibility database: nothing is found in it, and
  what is kept is forgotten at once.
- **`NtPowerInformation`** knows the processors, the battery, what the machine can do and what is asked of
  it. The computer never sleeps, so `NtSetThreadExecutionState` only keeps what each thread asks for.
- **The resolution of the timers** is always one millisecond: `NtSetTimerResolution` does not change it.
- **`NtRaiseHardError`** shows the message and waits for the answer. With `OptionShutdownSystem` the
  computer restarts in an orderly way, without a blue screen.
- **`NtGetNlsSectionPtr`** gives the tables of the code pages and of capital letters, which are made when
  they are asked for. Those for sorting and normalizing are not described anywhere.
- **Mailslots** (`NtCreateMailslotFile`) only take messages of this computer: neither `\\*\mailslot` nor
  another computer.
- **Several heaps**: `RtlCreateHeap` ignores the routine that asks for more memory. `RtlWalkHeap` does
  not say how much could be added to each region.
- **`LdrLoadAlternateResourceModule`** loads the first file `.mui` in the languages of the user.

### Variables of the firmware

`NtQuerySystemEnvironmentValueEx`, `NtSetSystemEnvironmentValueEx` and
`NtEnumerateSystemEnvironmentValuesEx` ask the firmware when it is UEFI. With a BIOS they are not
implemented, as in Windows. They need the privilege `SeSystemEnvironmentPrivilege`.

### Confined programs

`NtCreateLowBoxToken` makes the credentials of an app container, and `CreateProcessW` opens programs in one
(`PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES`). The kernel confines them, besides what their low
integrity already does:

- Files: only what has a rule for the package, for one of its capabilities or for all the packages. The
  folders of the system have one to read and run. They reach no other drive and no shared folder.
- Objects with a name are their own, and so are pipes, which have to start with `LOCAL\`. They cannot
  open other processes nor use mailslots.
- Network: `internetClient` and `internetClientServer` let them talk to the Internet, and
  `privateNetworkClientServer` to the local network. They can always listen, but only the last two let others
  call them: one from the Internet, and the other from the local network. As in Windows, a connection that is
  not allowed fails with `WSAEACCES`, and a datagram is lost without an error. In this computer they only
  reach those of their own package, and are only reached by them: what others send is lost, and connections
  get no answer.

What counts as the local network depends on the kind of network, as in Windows: in a public one, which is what
it is until someone says otherwise, everything counts as the Internet. `netsh interface set interface
"Ethernet" category=private` makes it private.

Each network keeps its own kind. It is told from the others by the physical address of its router and, if it
is a wireless one, by its name. The kernel finds out that address, and takes the network for a public one until
`services.exe` tells it otherwise (`NtSetNetwork`, `SET_CATEGORY`), which looks for it in
`HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\NetworkList`. `Profiles` and `Signatures\Unmanaged` have there
the same values as in Windows. A network without a router is not kept.

Names are asked for by `services.exe`, as the `Dnscache` service does in Windows, so they work with any of the
three capabilities, wherever the DNS server is. Without any, there are no names.

What is different from Windows: the registry can still be read whole, because each program reads its files,
and cannot be written, so there is no place in it for each package (`GetAppContainerRegistryLocation`).
Windows and the clipboard are only protected by the integrity level.

### ALPC ports

Connecting with and without waiting, handles, shared memory, credentials, cancelling and completion
ports work. Microsoft does not document any of it. What is known comes from the headers of System
Informer and from [OpenVMM](https://github.com/microsoft/openvmm), which is Microsoft's and has tests that
pass on Windows. `nativas.exe` checks the same things here. This is what is missing, or had to be decided:

- What is sent before the server accepts fails with `STATUS_PORT_DISCONNECTED`.
- A port accepts no handles unless it has `ALLOW_DUP_OBJECT` and their type is in `DupObjectTypes`: a
  zero there allows none. Keys of the registry and ports cannot travel. Asking for more access than the
  sender has fails with `STATUS_ACCESS_DENIED`.
- A secure view cannot be written to by anyone once it is sent. If the section is not secure, the flag
  is ignored, and the view arrives without it. A section that already existed cannot be secure.
- `NtAlpcImpersonateClientOfPort` needs the client to allow it, in its port or in the message. A client can
  only act on behalf of the server if the message says so. An anonymous one is not supported.
- `NtAlpcOpenSenderProcess`, `NtAlpcOpenSenderThread` and `NtAlpcQueryInformationMessage` need a message
  that has not been answered yet. Those that expect no answer are forgotten when they are received,
  unless they carry something.
- `NtAlpcConnectPortEx` does not take a security descriptor for the server: it returns not supported.
- The attributes for direct messages and for working on behalf of another are not supported.
- Of the limits of a port, `MemoryBandwidth` and `MaxPoolUsage` do nothing. At most 4096 messages wait.
- `NtAlpcQueryInformation` knows the classes 0, 3 and 12, `NtAlpcSetInformation` 1, 2, 6, 7, 8 and 10, and
  `NtAlpcQueryInformationMessage` 0, 1 and 3.
- The memory given to `AlpcRegisterCompletionList` only keeps its state, in a format of its own:
  the messages are taken from the port when they are asked for.

### Notices of changes (WNF)

A name has up to 4096 bytes of data and a stamp that grows with each change, and the programs that
subscribe to it are told (`NtCreateWnfStateName`, `NtUpdateWnfStateData`,
`RtlSubscribeWnfStateChangeNotification`…). Permanent names are kept on disk. Microsoft does not document
any of this: it is made from the headers of System Informer and from public research, and it has not been
compared with a real Windows.

- Of the names of Windows, only `WNF_SHEL_QUIETHOURS_ACTIVE_PROFILE_CHANGED` («Do not disturb») is here.
  Nothing in windrost changes it by itself: it is worth 0 until a program writes it. The others are not
  found.
- Another scope than one's own cannot be chosen: with `ExplicitScope`, the names of a session, a user or
  a process are not supported.
- Only changes in the data are told, not that a name has been deleted. Several changes in a row can
  arrive as one, with the last data.
- The type of the data is told to whoever subscribes, but it is not checked.
- The names are kept in a file of their own and not in the registry.

### Traces

A program can start a session, listen to others that register as providers, and read what they emit from
a file or while it arrives (`StartTraceW`, `EnableTraceEx2`, `ProcessTrace`…). What is different from
Windows:

- The files `.etl` have the format of Windows (`comun/src/etl.rs`): those of Windows are read here, also
  the compressed ones and those of 32 bits, and those of windrost have the same structure. Microsoft only
  documents a part of it, so the rest comes from public descriptions and from files made by a real
  Windows. Six of those have been read inside windrost, and every event is the same as with another
  reader. The ones that windrost writes have not been opened yet with the tools of Windows.
- Files are written without compressing: `StartTraceW` with the mode for that gives
  `ERROR_NOT_SUPPORTED`. Of the compressed ones, only those of XPRESS, which are those that Windows
  writes, are read.
- The events of the kernel whose class is not known here arrive with a `ProviderId` of zeros. The speed of
  the processor in the header is 0.
- Each processor fills its own blocks, as in Windows, so a circular file can lack events in the middle,
  unless the session asks for `EVENT_TRACE_NO_PER_PROCESSOR_BUFFERING`.
- Private sessions do not exist, nor does the `Circular Kernel Context Logger`.
- What each event has inside is told by `tdh`, in [its own section](#what-the-events-have-inside-tdh).
- `NtTraceControl` only creates the identifier of an activity, and `NtTraceEvent` only takes the old
  events, with their header. The rest is not documented.
- `EventWriteEx` ignores the filter of sessions.

### What the events have inside (tdh)

`tdh.dll` knows the events of three places: those of the kernel, from its MOF classes; those of
TraceLogging, which carry their description; and those of the manifests that the program loads with
`TdhLoadManifest`, which are XML. It gives their names and properties (`TdhGetEventInformation`,
`TdhGetProperty`), their maps, and their values as text (`TdhFormatProperty`). What is different from
Windows:

- No provider is registered in the system. `TdhEnumerateProviders` only gives that of the kernel and those
  of the manifests that the program has loaded. The rest of the events give `ERROR_NOT_FOUND`.
- Compiled manifests are not read: `TdhLoadManifestFromBinary`, `TdhLoadManifestFromMemory` and
  `TdhUnloadManifestFromMemory` give `ERROR_NOT_SUPPORTED`. Microsoft does not document their format.
- So do the messages of WPP (`TdhOpenDecodingHandle`, `TdhGetWppProperty`, `TdhGetWppMessage`…), the
  filters by what an event has inside (`TdhCreatePayloadFilter`, `TdhAggregatePayloadFilters`…) and
  `TdhEnumerateProviderFilters`, if the manifest has filters.
- In a manifest, the maps of patterns are ignored, and so are the messages of `messageFileName`: the
  texts have to be in the XML.
- The names of the usual levels and opcodes are always in English. Whether they are the same, letter by
  letter, as those of a real Windows has not been compared.

### What the kernel does (NT Kernel Logger)

A session called `NT Kernel Logger`, or another one with `EVENT_TRACE_SYSTEM_LOGGER_MODE` (eight in all),
receives what `EnableFlags` asks for: processes, threads, images, thread switches and those that become
ready, system calls, the disk, files, page faults, `VirtualAlloc`, the network, ALPC messages and the
samples of the clock. The events have the versions and the contents of those of Windows 11
(`comun/src/mof.rs`), with which the ones that nativas checks have been compared. Paths are those of the
device (`\Device\HarddiskVolume1\…`), and as in Windows some events do not say who causes them: system
calls, the network, the end of what the disk does and the processes that there already were. The samples
need `SeSystemProfilePrivilege`; they are the only ones not compared, because the virtual machine with
Windows had none to give. What is different:

- These flags give `ERROR_NOT_SUPPORTED`: `DPC`, `INTERRUPT`, `DRIVER`, `SPLIT_IO`, `VAMAP`, `JOB`,
  `DBGPRINT`, `PROCESS_COUNTERS`, `MEMORY_HARD_FAULTS` and `REGISTRY`. The registry is kept by a program,
  not by the kernel. With `MEMORY_PAGE_FAULTS`, a page that comes back from the disk is a
  `HardPageFault`.
- `SysCallAddress` is the place in `ntdll` that the call comes from: the kernel has only one entry.
- The events of the disk do not know which file they are of: `FileObject` is 0. So are `DiskNumber` and
  `IrpFlags`, and `HighResResponseTime` is in units of 100 ns.
- The end of a request to a file (`OperationEnd`) gives how many bytes only when opening it: otherwise
  `ExtraInfo` is 0.
- The clock samples 100 times a second, not 1000.
- `TcpIp` says that something has been received when the program reads it, and `ALPC` gives only what is
  sent and received.
- The switches of threads are those of version 2. Windows 11 uses the fifth one, which it does not declare.
- Windows also tells other kinds of event, such as the path of what is deleted or renamed
  (`FileIo_PathOperation`), the changes of the name of a thread and the rest of the configuration of the
  machine.
- In the threads, where the stack of the kernel is stays at 0, and so does the speed of the processor in
  `SystemConfig_CPU`. The only configuration that is told is that one. Their names are empty.
- If there are more events than fit in 1 MB for each processor in 20 ms, or than the disk can write, they
  are lost and counted in `EventsLost`.

### Transactions

Those of the kernel work: transactions, transaction managers, resource managers and enlistments, with
their notifications. In the registry, what is changed through the keys of a transaction is written all
at once when it is committed. What is different from Windows:

- There are no log files. Transaction managers and resource managers have to be volatile, and nothing
  is left to recover after turning the computer off.
- The disk does not take part. With a transaction in the thread (`RtlSetCurrentTransaction`), files can
  only be opened to read them: anything else is not supported.
- In the registry, as in Windows, whoever changes from outside what a transaction has touched rolls it
  back, and nobody else can create a key that a transaction has already created
  (`STATUS_OBJECT_NAME_NOT_FOUND`). Of two transactions, only the first one can change a key: the other
  gets `STATUS_TRANSACTIONAL_CONFLICT`.
- Transactions are not sent to other computers: `NtPropagationComplete` and `NtPropagationFailed` say
  that nobody has asked for it.
- `NtGetNotificationResourceManager` cannot be asynchronous. A completion port does work.

## They are not exported

Wine lists 28 more names that only exist in the 32-bit `ntdll`. 64-bit Windows does not have them, and
neither does windrost:

- Arithmetic with 64 bits: `RtlConvertLongToLargeInteger`, `RtlConvertUlongToLargeInteger`,
  `RtlEnlargedIntegerMultiply`, `RtlEnlargedUnsignedDivide`, `RtlEnlargedUnsignedMultiply`,
  `RtlExtendedIntegerMultiply`, `RtlExtendedLargeIntegerDivide`, `RtlExtendedMagicDivide`,
  `RtlInterlockedCompareExchange64`, `RtlLargeIntegerAdd`, `RtlLargeIntegerArithmeticShift`,
  `RtlLargeIntegerDivide`, `RtlLargeIntegerNegate`, `RtlLargeIntegerShiftLeft`,
  `RtlLargeIntegerShiftRight` and `RtlLargeIntegerSubtract`.
- From a 32-bit program to a 64-bit one, with their `Zw` names: `NtWow64AllocateVirtualMemory64`,
  `NtWow64GetNativeSystemInformation`, `NtWow64IsProcessorFeaturePresent`,
  `NtWow64QueryInformationProcess64`, `NtWow64ReadVirtualMemory64` and
  `NtWow64WriteVirtualMemory64`.

## Where they are in the code

In `usuario/ntdll/src`, the lists `answers!` (a fixed answer) and `nothing!` (nothing, or zero) of
`misc.rs`, `rest.rs` and `parse.rs`. The few others are functions of their own. When one starts to
work, take it out of its list and of this page.

`C:\Pruebas\nativas.exe` checks that they are exported and the answer of some of them. None has been
compared with a real Windows.
