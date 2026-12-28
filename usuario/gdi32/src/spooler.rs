//! El resto de `winspool.drv`, que no tiene impresoras que manejar, y las funciones con las que
//! dibujan los controladores de impresora, que mi-os no carga.

use crate::{Bool, INVALID_HANDLE, INVALID_PARAMETER, TRUE, fail};

const NOT_SUPPORTED: u32 = 50;
const INVALID_PRINTER_NAME: u32 = 1801;
const NOT_IMPLEMENTED: u32 = 0x8000_4001;

macro_rules! refusals {
    ($($error:expr => { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u64 {
            fail($error);
            0
        }
    )*)* };
}

macro_rules! answers {
    ($($answer:expr => $result:ty { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> $result {
            $answer
        }
    )*)* };
}

macro_rules! nothing {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() {}
    )* };
}

/// Listas vacías, que se consiguen siempre.
macro_rules! empty {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            _server: u64,
            _environment: u64,
            _level: u32,
            _target: *mut u8,
            _size: u32,
            needed: *mut u32,
            count: *mut u32,
        ) -> Bool {
            if needed.is_null() || count.is_null() {
                return fail(INVALID_PARAMETER);
            }
            // SAFETY: lo garantiza quien llama.
            unsafe { (*needed, *count) = (0, 0) };
            TRUE
        }
    )* };
}

/// Lo mismo, sin preguntar de qué clase de máquina.
macro_rules! empty_short {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            server: u64,
            level: u32,
            target: *mut u8,
            size: u32,
            needed: *mut u32,
            count: *mut u32,
        ) -> Bool {
            // SAFETY: lo garantiza quien llama.
            unsafe { EnumPrinterDriversW(server, 0, level, target, size, needed, count) }
        }
    )* };
}

refusals! {
    // De una impresora abierta, y no se abre ninguna.
    INVALID_HANDLE => {
        AbortPrinter AddFormA AddFormW AddJobA AddJobW CloseSpoolFileHandle ConfigurePortA
        ConfigurePortW DeleteFormA DeleteFormW DeletePrinter DeletePrinterIC DevQueryPrint
        DevQueryPrintEx EndDocPrinter EndPagePrinter EnumFormsA EnumFormsW EnumJobsA
        EnumJobsW EnumPrintProcessorDatatypesA EnumPrintProcessorDatatypesW EnumPrintersA
        FindClosePrinterChangeNotification FindNextPrinterChangeNotification FlushPrinter
        FreePrinterNotifyInfo GetDefaultPrinterA GetFormA GetFormW GetJobA GetJobW
        GetPrintExecutionData GetPrintProcessorDirectoryA GetPrintProcessorDirectoryW
        GetPrinterA GetPrinterDriver2A GetPrinterDriver2W GetPrinterDriverA
        GetPrinterDriverDirectoryA GetPrinterDriverDirectoryW GetPrinterDriverW
        IsValidDevmodeA IsValidDevmodeW OpenPrinter2A OpenPrinter2W OpenPrinterA
        PlayGdiScriptOnPrinterIC PrinterProperties ReadPrinter ResetPrinterA ResetPrinterW
        ScheduleJob SetDefaultPrinterA SetDefaultPrinterW SetFormA SetFormW SetJobA SetJobW
        SetPortA SetPortW SetPrinterA SetPrinterW StartPagePrinter WritePrinter XcvDataW
        CommitSpoolData CreatePrinterIC FindFirstPrinterChangeNotification
        GetSpoolFileHandle StartDocPrinterA StartDocPrinterW WaitForPrinterChange
    }
    INVALID_PRINTER_NAME => {
        AddPrinterA AddPrinterW ConnectToPrinterDlg
    }
    NOT_SUPPORTED => {
        AddMonitorA AddMonitorW AddPortA AddPortW AddPrintProcessorA AddPrintProcessorW
        AddPrintProvidorA AddPrintProvidorW AddPrinterConnection2A AddPrinterConnection2W
        AddPrinterConnectionA AddPrinterConnectionW AddPrinterDriverA AddPrinterDriverExA
        AddPrinterDriverExW AddPrinterDriverW DeleteMonitorA DeleteMonitorW DeletePortA
        DeletePortW DeletePrintProcessorA DeletePrintProcessorW DeletePrintProvidorA
        DeletePrintProvidorW DeletePrinterConnectionA DeletePrinterConnectionW
        DeletePrinterDriverA DeletePrinterDriverExA DeletePrinterDriverExW
        DeletePrinterDriverW PrinterMessageBoxA PrinterMessageBoxW
        BRUSHOBJ_hGetColorTransform BRUSHOBJ_pvAllocRbrush BRUSHOBJ_pvGetRbrush
        BRUSHOBJ_ulGetBrushColor CLIPOBJ_bEnum CLIPOBJ_cEnumStart CLIPOBJ_ppoGetPath
        EngAlphaBlend EngAssociateSurface EngBitBlt EngCheckAbort EngComputeGlyphSet
        EngCopyBits EngCreateBitmap EngCreateClip EngCreateDeviceBitmap
        EngCreateDeviceSurface EngCreatePalette EngCreateSemaphore EngDeletePalette
        EngDeleteSurface EngEraseSurface EngFillPath EngFindResource EngGetDriverName
        EngGetPrinterDataFileName EngGradientFill EngLineTo EngLoadModule EngLockSurface
        EngMarkBandingSurface EngPaint EngPlgBlt EngQueryEMFInfo EngStretchBlt
        EngStretchBltROP EngStrokeAndFillPath EngStrokePath EngTextOut EngTransparentBlt
        FONTOBJ_cGetAllGlyphHandles FONTOBJ_cGetGlyphs FONTOBJ_pQueryGlyphAttrs FONTOBJ_pfdg
        FONTOBJ_pifi FONTOBJ_pvTrueTypeFontFile FONTOBJ_pxoGetXform PATHOBJ_bEnum
        PATHOBJ_bEnumClipLines STROBJ_bEnum STROBJ_bEnumPositionsOnly
        STROBJ_bGetAdvanceWidths STROBJ_dwGetCodePage XFORMOBJ_bApplyXform
        XFORMOBJ_iGetXform XLATEOBJ_cGetPalette XLATEOBJ_hGetColorTransform XLATEOBJ_iXlate
        XLATEOBJ_piVector
    }
}

answers! {
    INVALID_HANDLE => u32 {
        DeleteJobNamedProperty DeletePrinterDataA DeletePrinterDataExA DeletePrinterDataExW
        DeletePrinterDataW DeletePrinterKeyA DeletePrinterKeyW EnumJobNamedProperties
        EnumPrinterDataA EnumPrinterDataExA EnumPrinterDataExW EnumPrinterDataW
        EnumPrinterKeyA EnumPrinterKeyW GetJobNamedPropertyValue GetPrinterDataA
        GetPrinterDataExA GetPrinterDataExW GetPrinterDataW SetJobNamedProperty
        SetPrinterDataA SetPrinterDataExA SetPrinterDataExW SetPrinterDataW
    }
    NOT_IMPLEMENTED => u32 {
        CorePrinterDriverInstalledA CorePrinterDriverInstalledW
        CreatePrintAsyncNotifyChannel DeletePrinterDriverPackageA
        DeletePrinterDriverPackageW GetCorePrinterDriversA GetCorePrinterDriversW
        GetPrintOutputInfo GetPrinterDriverPackagePathA GetPrinterDriverPackagePathW
        InstallPrinterDriverFromPackageA InstallPrinterDriverFromPackageW
        RegisterForPrintAsyncNotifications ReportJobProcessingProgress
        UnRegisterForPrintAsyncNotifications UploadPrinterDriverPackageA
        UploadPrinterDriverPackageW
    }
    -1 => i32 {
        AdvancedDocumentPropertiesA AdvancedDocumentPropertiesW DeviceCapabilitiesA
        DocumentPropertiesA ExtDeviceMode
    }
    0 => u32 {
        RouterFreeBidiResponseContainer
    }
}

empty! {
    EnumPrintProcessorsA EnumPrintProcessorsW EnumPrinterDriversA EnumPrinterDriversW
}

empty_short! {
    EnumMonitorsA EnumMonitorsW EnumPortsA EnumPortsW
}

nothing! {
    FreePrintNamedPropertyArray FreePrintPropertyValue EngAcquireSemaphore EngDeleteClip
    EngDeletePath EngDeleteSemaphore EngFreeModule EngGetCurrentCodePage EngMultiByteToUnicodeN
    EngQueryLocalTime EngReleaseSemaphore EngUnicodeToMultiByteN EngUnlockSurface
    FONTOBJ_vGetInfo PATHOBJ_vEnumStart PATHOBJ_vEnumStartClipLines PATHOBJ_vGetBounds
    STROBJ_vEnumStart
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn MultiByteToWideChar(
        page: u32,
        flags: u32,
        text: *const u8,
        length: i32,
        target: *mut u16,
        room: i32,
    ) -> i32;
    fn WideCharToMultiByte(
        page: u32,
        flags: u32,
        text: *const u16,
        length: i32,
        target: *mut u8,
        room: i32,
        default: *const u8,
        used: *mut i32,
    ) -> i32;
}

/// Los tamaños van en bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EngMultiByteToWideChar(
    page: u32,
    target: *mut u16,
    room: i32,
    text: *const u8,
    length: i32,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { MultiByteToWideChar(page, 0, text, length, target, room / 2) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EngWideCharToMultiByte(
    page: u32,
    text: *const u16,
    size: i32,
    target: *mut u8,
    room: i32,
) -> i32 {
    let none = core::ptr::null_mut();
    // SAFETY: igual.
    unsafe { WideCharToMultiByte(page, 0, text, size / 2, target, room, none, none.cast()) }
}
