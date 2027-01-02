//! The C library: which arguments its functions take, which are not in any file of Windows, and what it
//! shares with the program, which in 32 bits is smaller.

use crate::gateway::{self, Call, Own, call_32, give};
use crate::{call, cxx, fail, function, low, printf, read, seh, thread, write};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use comun::user::Lock;
use core::arch::global_asm;

const LIBRARY: &str = "msvcrt.dll";

/// The functions with the same arguments, as in `signatures.txt`. Besides, `p` is a `FILE *` and `c=name`
/// a function that the program gives.
const FUNCTIONS: &[(&str, &str)] = &[
    ("i i u i", "asctime_s _wasctime_s"),
    ("i i i u", "_mbsncat_s _strset_s_l"),
    ("i i i", "_cwait _strset _wcsset _iscntrl_l _isctype_l _isdigit_l _isgraph_l _islower_l _isprint_l
        _ispunct_l _isspace_l _isupper_l _iswalnum_l _iswalpha_l _iswcntrl_l _iswdigit_l _iswgraph_l
        _iswlower_l _iswprint_l _iswpunct_l _iswspace_l _iswupper_l _iswxdigit_l _isxdigit_l _atoi_l
        _atodbl _mbsspn"),
    ("i i", "raise fegetenv feholdexcept fesetenv feupdateenv fesetround _set_output_format _fgetchar
        _get_output_format"),
    ("i", "fegetround _get_current_locale"),
    ("i p", "clearerr_s"),
    ("i i u u i u i", "bsearch_s"),
    ("i i u", "mblen"),
    ("f f f f", "fmaf"),
    ("f i", "nanf"),
    ("q i Im i", "wcstoimax wcstoumax"),
    ("q i Im i i", "_strtoi64_l _strtoui64_l _wcstoi64_l _wcstoui64_l"),
    ("-", "_tzset _cexit _c_exit abort _fpreset _endthread _invalid_parameter_noinfo _purecall terminate
        _invalid_parameter_noinfo_noreturn _lock_locales _unlock_locales"),
    ("- u", "srand _sleep _beep"),
    ("- i", "free _free_base perror exit _exit _Exit quick_exit _amsg_exit __set_app_type _set_app_type
        _lock _unlock _endthreadex _wperror _aligned_free _ftime32 _ftime64 _ftime _free_locale
        _set_doserrno _set_errno"),
    ("i", "_getpid _getch _getche _getwch _ungetch _getdrive getchar getwchar rand _fcloseall _flushall
        _errno __doserrno clock _kbhit _getmbcp _heapchk _heapmin _get_heap_handle _query_new_mode
        ___mb_cur_max_func ___lc_codepage_func __pctype_func __pwctype_func __p__commode __p__fmode
        __p__osver __p__winmajor __p__winminor __p__winver __p__acmdln __p__wcmdln __p___argc
        __p__timezone __p__daylight __p__dstbias __p__pgmptr __p__wpgmptr __daylight __timezone __dstbias
        _getmaxstdio _get_narrow_winmain_command_line _get_wide_winmain_command_line _query_app_type
        _get_printf_count_output __uncaught_exceptions __uncaught_exception
        _initialize_narrow_environment _initialize_wide_environment _resetstkoflw __lconv_init
        ___lc_collate_cp_func ___lc_handle_func _Getdays _Getmonths _Gettnames _W_Getdays _W_Getmonths
        _W_Gettnames __fpe_flt_rounds"),
    ("u i u i i i", "_Strftime _Wcsftime"),
    ("i Zm i u i", "_get_tzname"),
    ("i p Im Im Im", "_get_stream_buffer_pointers"),
    ("u", "_clearfp _statusfp _getdrives"),
    ("i i", "abs labs atoi atol _wtoi _wtol tolower toupper isalnum isalpha isblank iscntrl isdigit isgraph
        isleadbyte islower isprint ispunct isspace isupper isxdigit iswalnum iswalpha iswblank iswcntrl
        iswdigit iswgraph iswlower iswprint iswpunct iswspace iswupper iswxdigit iswascii towlower towupper
        _tolower _toupper __isascii __toascii __iscsym __iscsymf btowc wctype
        _close _commit _dup _eof _isatty putchar putwchar _fputchar _umask _chdrive _putch _putwch _rmdir
        _wrmdir remove _wremove _unlink _wunlink _chdir _wchdir _mkdir _wmkdir system _wsystem puts _putws
        getenv _wgetenv _strdup _wcsdup _strlwr _strupr _strrev _wcslwr _wcsupr _wcsrev _putenv _wputenv
        _ismbblead _cputs _mktemp _wmktemp tmpnam _wtmpnam strerror _wcserror _strerror gets _filelength
        _tell _get_osfhandle _findclose _set_new_mode _set_error_mode _configthreadlocale _set_fmode
        _get_fmode _setmbcp _get_errno _get_doserrno _mbsinc _mbslwr _configure_narrow_argv
        _configure_wide_argv asctime _wasctime _time32 _localtime32 _gmtime32 _mktime32 _mkgmtime32 _ctime32
        _wctime32 _localtime64 _gmtime64 _ctime64 _wctime64 _strdate _strtime _wstrtime _setmaxstdio
        _set_printf_count_output _findclose _get_timezone _get_daylight _get_dstbias _umask rand_s
        _isalpha_l _ftime64_s __std_terminate _putwch _get_osfhandle"),
    ("i u", "malloc _malloc_base _callnewh __p___mb_cur_max"),
    ("u i", "strlen wcslen _mbstrlen _msize"),
    ("i i i", "strcmp strcoll _stricmp _strcmpi _stricoll wcscmp wcscoll _wcsicmp _wcsicoll strchr strrchr
        strstr strpbrk strcat strcpy strtok wcschr wcsrchr wcsstr wcspbrk wcscat wcscpy wcstok _mbschr
        _mbsrchr _mbscmp _mbsicmp _mbsstr _mbstok _mbspbrk _access _waccess _access_s _waccess_s _chmod
        _wchmod _dup2 _setmode rename _wrename _creat _wcreat setlocale _wsetlocale _create_locale
        _wcreate_locale _chsize _open_osfhandle _putenv_s _wputenv_s _stat32 _stat64 _stat32i64 _stat64i32
        _wstat32 _wstat64 _wstat32i64 _wstat64i32 _fstat32 _fstat64 _fstat32i64 _fstat64i32 _findfirst64
        _findfirst64i32 _findnext64 _findnext64i32 _findfirsti64 _findnexti64 _wfindfirst64 _wfindnext64
        _wfindfirst64i32 _wfindnext64i32 _wfindfirsti64 _wfindnexti64 _utime32 _utime64 _wutime32
        _wutime64 _futime32 _futime64 _gmtime64_s _gmtime32_s _localtime64_s _localtime32_s
        _tempnam _wtempnam _isctype _isalnum_l _tolower_l _toupper_l _towlower_l _towupper_l
        "),
    ("i i u", "realloc _realloc_base _expand _strlwr_s _strupr_s _wcslwr_s _wcsupr_s tmpnam_s _wtmpnam_s
        _mktemp_s _wmktemp_s _strdate_s _strtime_s gets_s _getcwd _wgetcwd _strnset wctomb "),
    ("i u u", "calloc _calloc_base _aligned_malloc iswctype _isleadbyte_l"),
    ("u u u", "_controlfp _control87"),
    ("i i u u", "_recalloc _aligned_realloc _controlfp_s"),
    ("i u u u", "_aligned_offset_malloc"),
    ("i i i u", "memcmp memcpy memmove memset strncat strncmp strncpy _strnicmp wcsncat wcsncmp wcsncpy
        _wcsnicmp _memicmp _read _write _fullpath _wfullpath _wcsnset mbtowc _strnicoll _wcsnicoll
        _mbsnbcpy _mbsnbcmp "),
    ("i i i u i", "_strnicmp_l _wcsnicmp_l"),
    ("i i i i u", "_memccpy"),
    ("i i i i", "_itoa _ltoa _ultoa _itow _ltow _ultow _open _wopen _lseek _locking _getdcwd _wgetdcwd _stricmp_l
        _wcsicmp_l _strcoll_l _wcscoll_l _iswctype_l"),
    ("i i u i", "memchr wmemchr _pipe"),
    ("i i i i i", "_sopen _wsopen"),
    ("i i i i i i", "_sopen_s _wsopen_s "),
    ("i i i i i i i", "_sopen_dispatch _wsopen_dispatch"),
    ("u i i", "strcspn strspn wcscspn wcsspn"),
    ("u i u", "strnlen wcsnlen __strncnt"),
    ("u i i u", "mbstowcs wcstombs strxfrm wcsxfrm"),
    ("u i u i i", "strftime wcsftime"),
    ("u i u i i i", "_strftime_l _wcsftime_l"),
    ("u i i i", "wcrtomb"),
    ("u i i u i", "mbrtowc"),
    ("u i u i", "mbrlen"),
    ("u i Im u i", "mbsrtowcs wcsrtombs"),
    ("i Zm i u i u", "mbstowcs_s wcstombs_s"),
    ("i i i u i", "wctomb_s "),
    ("i i u i", "strcpy_s strcat_s wcscpy_s wcscat_s _mbscpy_s _mbscat_s "),
    ("i i u i u", "strncpy_s strncat_s wcsncpy_s wcsncat_s memcpy_s memmove_s wmemcpy_s wmemmove_s"),
    ("i i i Im", "strtok_s wcstok_s"),

    ("i Im Zm i", "_dupenv_s _wdupenv_s"),
    ("i Zm i u i", "getenv_s _wgetenv_s"),
    ("i Im", "_get_pgmptr _get_wpgmptr"),
    ("i i Im i", "strtol strtoul wcstol wcstoul"),
    ("i i Im i i", "_strtol_l _strtoul_l _wcstol_l _wcstoul_l"),
    ("q i Im i", "strtoll strtoull wcstoll wcstoull _strtoi64 _strtoui64 _wcstoi64 _wcstoui64 strtoimax
        strtoumax"),
    ("q i", "atoll _wtoll _atoi64 _wtoi64 _time64 _mktime64 _mkgmtime64 _telli64 _filelengthi64"),
    ("q q", "llabs _abs64 _byteswap_uint64"),
    ("q i q i", "_lseeki64"),
    ("i i q", "_chsize_s"),
    ("q i i", "div ldiv"),
    ("i q i i", "_i64toa _ui64toa _i64tow _ui64tow"),
    ("i q i u i", "_i64toa_s _ui64toa_s _i64tow_s _ui64tow_s"),
    ("u u", "_byteswap_ulong _byteswap_ushort"),
    ("u u i", "_rotl _rotr _lrotl _lrotr"),
    ("q q i", "_rotl64 _rotr64"),
    ("- i i i", "_swab _searchenv _wsearchenv"),
    ("- i i i i i", "_splitpath _wsplitpath _makepath _wmakepath"),
    ("i i i u i u i u i u", "_splitpath_s _wsplitpath_s"),
    ("i i u i i i i", "_makepath_s _wmakepath_s"),
    ("- i i u", "_assert _wassert"),
    ("d d", "acos asin atan ceil cos cosh exp fabs floor log log10 sin sinh sqrt tan tanh acosh asinh atanh
        cbrt erf erfc exp2 expm1 log1p log2 logb nearbyint rint round trunc tgamma lgamma _chgsign _logb
        _j0 _j1"),
    ("d d d", "atan2 fmod pow fmax fmin fdim hypot _hypot copysign _copysign nextafter _nextafter remainder"),
    ("d d d d", "fma"),
    ("d d i", "ldexp frexp modf _scalb scalbn scalbln"),
    ("d i", "atof _wtof nan"),
    ("d i Im", "strtod wcstod strtold"),
    ("d i Im i", "_strtod_l _wcstod_l"),
    ("f i Im", "strtof wcstof"),
    ("d i d", "_jn"),
    ("d i i", "_difftime32"),
    ("d q q", "_difftime64"),
    ("f f", "acosf asinf atanf ceilf cosf coshf expf fabsf floorf logf log10f sinf sinhf sqrtf tanf tanhf
        acoshf asinhf atanhf cbrtf erff erfcf exp2f expm1f log1pf log2f logbf nearbyintf rintf roundf
        truncf tgammaf lgammaf"),
    ("f f f", "atan2f fmodf powf fmaxf fminf fdimf hypotf _hypotf copysignf _copysignf nextafterf remainderf"),
    ("f f i", "ldexpf frexpf modff scalbnf"),
    ("i d", "_finite _isnan _fpclass _dclass _dsign lround lrint ilogb"),
    ("i f", "_fdclass _fdsign lroundf lrintf ilogbf _finitef _isnanf"),
    ("q d", "llround llrint"),
    ("q f", "llroundf llrintf"),
    ("i p", "fclose fflush fgetc getc feof ferror _fileno ftell fgetwc getwc _getw _pclose _fflush_nolock
        _fgetc_nolock _getc_nolock _filbuf _fclose_nolock"),
    ("- p", "rewind clearerr _lock_file _unlock_file"),
    ("i i p", "fputc putc ungetc fputs fputwc putwc ungetwc fputws _putw _flsbuf _fputc_nolock _putc_nolock
        _ungetc_nolock"),
    ("i p i", "fgetpos fsetpos"),
    ("- p i", "setbuf"),
    ("i i i p", "fgets fgetws"),
    ("p i i p", "freopen _wfreopen"),

    ("u i u u p", "fread fwrite _fread_nolock _fwrite_nolock"),
    ("u i u u u p", "fread_s"),
    ("i p i i", "fseek"),
    ("i p q i", "_fseeki64"),
    ("q p", "_ftelli64"),
    ("i p i i u", "setvbuf"),
    ("p i i", "fopen _wfopen _fdopen _wfdopen _popen _wpopen"),
    ("p i i i", "_fsopen _wfsopen"),
    ("- i u u c=compare", "qsort"),
    ("i i i u u c=compare", "bsearch"),
    ("i i i i u c=compare", "_lfind"),
    ("- i u u c=compare_with i", "qsort_s"),
    ("i c=nothing", "atexit _crt_atexit _crt_at_quick_exit"),
    ("c=nothing c=nothing", "_onexit set_terminate set_unexpected _set_purecall_handler"),
    ("c=nothing", "_get_terminate"),
    ("c=number i c=number", "signal"),
    ("c=new c=new", "_set_new_handler"),
    ("c=invalid c=invalid", "_set_invalid_parameter_handler _set_thread_local_invalid_parameter_handler"),
    ("c=invalid", "_get_invalid_parameter_handler"),
    ("i i u c=thread i u i", "_beginthreadex"),
    ("i c=old_thread u i", "_beginthread"),
    ("i i i u i ", "_itoa_s _ltoa_s _ultoa_s _itow_s _ltow_s _ultow_s"),
    ("i i u i ", "strerror_s _wcserror_s"),
    ("i i u u u u", "_invoke_watson"),
];

/// What the program gives to the previous ones.
const SHAPES: &[(&str, &str)] = &[
    ("nothing", "-"),
    ("number", "- i"),
    ("compare", "i i i"),
    ("compare_with", "i i i i"),
    ("new", "i u"),
    ("invalid", "- i i i u i"),
    ("thread", "u i"),
    ("old_thread", "- i"),
];

/// In `msvcrt.dll`, and not in the one that came later, without a number they are of 32 bits.
const SHORT_TIMES: &[(&str, &str)] = &[
    ("time", "_time32"),
    ("localtime", "_localtime32"),
    ("gmtime", "_gmtime32"),
    ("mktime", "_mktime32"),
    ("_mkgmtime", "_mkgmtime32"),
    ("ctime", "_ctime32"),
    ("_wctime", "_wctime32"),
    ("difftime", "_difftime32"),
    ("_ftime", "_ftime32"),
    ("_stat", "_stat32"),
    ("_wstat", "_wstat32"),
    ("_fstat", "_fstat32"),
    ("_stati64", "_stat32i64"),
    ("_wstati64", "_wstat32i64"),
    ("_fstati64", "_fstat32i64"),
    ("_utime", "_utime32"),
    ("_wutime", "_wutime32"),
    ("_futime", "_futime32"),
];

/// The names that C++ gives in 32 bits, which say the convention and the size of the addresses.
const DECORATED: &[(&str, &str)] = &[
    ("??2@YAPAXI@Z", "malloc"),
    ("??_U@YAPAXI@Z", "malloc"),
    ("??3@YAXPAX@Z", "free"),
    ("??_V@YAXPAX@Z", "free"),
    ("?terminate@@YAXXZ", "terminate"),
];

pub fn shape(name: &str) -> Option<&'static str> {
    let found = SHAPES.iter().find(|one| one.0 == name).map(|one| one.1);
    found.or_else(|| crate::native::shape(name))
}

/// Those that are written here.
const OWN: &[(&str, Own)] = &[
    ("__iob_func", iob),
    ("__acrt_iob_func", iob_at),
    ("__getmainargs", main_arguments),
    ("__wgetmainargs", main_arguments),
    ("__p___argv", cell_of),
    ("__p___wargv", cell_of),
    ("__p__environ", cell_of),
    ("__p__wenviron", cell_of),
    ("__p___initenv", cell_of),
    ("__p___winitenv", cell_of),
    ("__tzname", zone_names),
    ("__p__tzname", zone_names),
    ("___lc_locale_name_func", locale_names),
    ("__p__iob", iob),
    ("__p__pctype", variable),
    ("__p__mbctype", variable),
    ("__sys_errlist", variable),
    ("__sys_nerr", variable),
    ("_spawnv", start_program),
    ("_spawnvp", start_program),
    ("_spawnve", start_program),
    ("_spawnvpe", start_program),
    ("_spawnl", start_program),
    ("_spawnlp", start_program),
    ("_spawnle", start_program),
    ("_spawnlpe", start_program),
    ("_wspawnv", start_program),
    ("_wspawnvp", start_program),
    ("_wspawnve", start_program),
    ("_wspawnvpe", start_program),
    ("_wspawnl", start_program),
    ("_wspawnlp", start_program),
    ("_wspawnle", start_program),
    ("_wspawnlpe", start_program),
    ("_execv", start_program),
    ("_execvp", start_program),
    ("_execve", start_program),
    ("_execvpe", start_program),
    ("_execl", start_program),
    ("_execlp", start_program),
    ("_execle", start_program),
    ("_execlpe", start_program),
    ("_wexecv", start_program),
    ("_wexecvp", start_program),
    ("_wexecve", start_program),
    ("_wexecvpe", start_program),
    ("_wexecl", start_program),
    ("_wexeclp", start_program),
    ("_wexecle", start_program),
    ("_wexeclpe", start_program),
    ("_get_initial_narrow_environment", environment),
    ("_get_initial_wide_environment", environment),
    ("_initterm", initterm),
    ("_initterm_e", initterm),
    ("__dllonexit", dll_on_exit),
    ("_initialize_onexit_table", start_exit_table),
    ("_register_onexit_function", add_to_exit_table),
    ("_execute_onexit_table", run_exit_table),
    ("localeconv", locale),
    ("__setusermatherr", nothing),
    ("_set_se_translator", nothing),
    ("_register_thread_local_exe_atexit_callback", nothing),
    ("_set_abort_behavior", nothing),
    ("_XcptFilter", nothing),
    ("__CppXcptFilter", nothing),
    ("_seh_filter_exe", nothing),
    ("_seh_filter_dll", nothing),
    ("_setjmp", seh::setjmp),
    ("_setjmp3", seh::setjmp),
    ("longjmp", seh::longjmp),
    ("_except_handler2", seh::except_handler3),
    ("_except_handler3", seh::except_handler3),
    ("_except_handler4_common", seh::except_handler4),
    ("_global_unwind2", seh::global_unwind),
    ("_local_unwind2", seh::local_unwind2),
    ("_local_unwind4", seh::local_unwind4),
    ("_CxxThrowException", cxx::throw),
    ("__CxxFrameHandler", cxx::frame_handler),
    ("__CxxFrameHandler2", cxx::frame_handler),
    ("__CxxFrameHandler3", cxx::frame_handler),
    ("__CxxLongjmpUnwind", nothing),
    ("__std_exception_copy", exception_copy),
    ("__std_exception_destroy", exception_destroy),
    ("lldiv", divide_long),
    ("fopen_s", open_file),
    ("_wfopen_s", open_file),
    ("freopen_s", open_file),
    ("_wfreopen_s", open_file),
    ("tmpfile_s", open_file),
    ("tmpfile", temporary_file),
    ("_findfirst", find),
    ("_findnext", find),
    ("_wfindfirst", find),
    ("_wfindnext", find),
];

/// Whether it is the gateway of one that keeps its level like `_except_handler3`.
pub fn is_old_handler(handler: u32) -> bool {
    *OLD_HANDLER.lock() == handler
}

static OLD_HANDLER: Lock<u32> = Lock::new(0);

// What is done with the numbers that are in the registers of x87, where a gateway does not reach.
global_asm!(
    ".code32",
    ".globl wow64_ftol",
    "wow64_ftol:",
    "push ebp",
    "mov ebp, esp",
    "sub esp, 16",
    "fnstcw word ptr [ebp - 2]",
    "movzx eax, word ptr [ebp - 2]",
    // Towards zero.
    "or eax, 0xC00",
    "mov word ptr [ebp - 4], ax",
    "fldcw word ptr [ebp - 4]",
    "fistp qword ptr [ebp - 16]",
    "fldcw word ptr [ebp - 2]",
    "mov eax, [ebp - 16]",
    "mov edx, [ebp - 12]",
    "mov esp, ebp",
    "pop ebp",
    "ret",
    // EAX: how many bytes. It touches each page on its way, so that the stack grows.
    ".globl wow64_chkstk",
    "wow64_chkstk:",
    "push ecx",
    "lea ecx, [esp + 8]",
    "2:",
    "cmp eax, 0x1000",
    "jb 3f",
    "sub ecx, 0x1000",
    "test dword ptr [ecx], ecx",
    "sub eax, 0x1000",
    "jmp 2b",
    "3:",
    "sub ecx, eax",
    "test dword ptr [ecx], ecx",
    "mov eax, esp",
    "mov esp, ecx",
    "mov ecx, [eax]",
    "mov eax, [eax + 4]",
    "push eax",
    "ret",
    ".code64",
);

unsafe extern "C" {
    fn wow64_ftol();
    fn wow64_chkstk();
}

/// Those that are already 32-bit code.
fn native(name: &'static str) -> Option<u32> {
    let plain = |function: unsafe extern "C" fn()| Some(low(function as *const () as u64));
    match name {
        "_ftol" | "_ftol2" | "_ftol2_sse" => return plain(wow64_ftol),
        "_chkstk" | "_alloca_probe" => return plain(wow64_chkstk),
        _ => {}
    }
    // `__libm_sse2_pow`: the arguments are in those of SSE, and the result too.
    if let Some(other) = name.strip_prefix("__libm_sse2_") {
        let target = crate::link_name(other, function(LIBRARY, other_name(other)?));
        // For numbers of 4 bytes, `movss` and `dword ptr`.
        let (kind, load) = match other.ends_with('f') {
            true => (0xF3, 0xD9),
            false => (0xF2, 0xDD),
        };
        let second = if kind == 0xF3 { 4 } else { 8 };
        // sub esp, 16; movsd [esp], xmm0; movsd [esp + second], xmm1; mov eax, target; call eax
        let mut code = alloc::vec![0x83, 0xEC, 16, kind, 0x0F, 0x11, 0x04, 0x24];
        code.extend([kind, 0x0F, 0x11, 0x4C, 0x24, second, 0xB8]);
        code.extend(target.to_le_bytes());
        // fstp [esp]; movsd xmm0, [esp]; add esp, 16; ret
        code.extend([0xFF, 0xD0, load, 0x1C, 0x24, kind, 0x0F, 0x10, 0x04, 0x24]);
        code.extend([0x83, 0xC4, 16, 0xC3]);
        return Some(gateway::piece(&code));
    }
    // `_CIpow`: the arguments are in the registers of x87, and the result too.
    let (other, count) = match name.strip_prefix("_CI")? {
        two @ ("pow" | "fmod" | "atan2") => (two, 2),
        one => (one, 1),
    };
    let target = crate::link_name(other, function(LIBRARY, other_name(other)?));
    // sub esp, 8 * count; fstp qword ptr [esp + ...]; mov eax, target; call eax; add esp; ret
    let room = count * 8;
    let mut code = alloc::vec![0x83, 0xEC, room];
    if count == 2 {
        code.extend([0xDD, 0x5C, 0x24, 8]);
    }
    code.extend([0xDD, 0x1C, 0x24, 0xB8]);
    code.extend(target.to_le_bytes());
    code.extend([0xFF, 0xD0, 0x83, 0xC4, room, 0xC3]);
    Some(gateway::piece(&code))
}

/// The one of the list, which lasts as long as the process.
fn other_name(name: &str) -> Option<&'static str> {
    let mut all = FUNCTIONS
        .iter()
        .flat_map(|group| group.1.split_ascii_whitespace());
    all.find(|one| *one == name)
}

/// Address for 32-bit code of something of the C library.
pub fn link(name: &'static str, address: u64) -> Option<u32> {
    if printf::has(name) {
        // Those of `user32.dll` with a list are the only `stdcall` ones.
        let places = if name.starts_with("wvsprintf") { 3 } else { 0 };
        return Some(gateway::to_own(address, name, printf::run, places));
    }
    if let Some((_, own)) = OWN.iter().find(|one| one.0 == name) {
        let at = match name.starts_with("__CxxFrameHandler") {
            true => cxx::gateway(name),
            false => gateway::to_own(address, name, *own, 0),
        };
        if name == "_except_handler3" {
            *OLD_HANDLER.lock() = at;
        }
        return Some(at);
    }
    if let Some(one) = cxx::types::ALL.iter().find(|one| one.0 == name) {
        return Some(gateway::to_own(address, one.0, one.1, one.2));
    }
    if let Some(data) = data(name).or_else(|| cxx::types::table(name)) {
        return Some(data);
    }
    let other = |list: &[(&str, &'static str)]| {
        let found = list.iter().find(|one| one.0 == name)?;
        Some((found.1, function(LIBRARY, found.1)))
    };
    let (name, address) = other(SHORT_TIMES)
        .or_else(|| other(DECORATED))
        .unwrap_or((name, address));
    let group = FUNCTIONS.iter().find(|group| {
        let mut names = group.1.split_ascii_whitespace();
        names.any(|one| one == name)
    });
    match group {
        Some(group) if address != 0 => {
            let signature = crate::signatures::parse(group.0.trim_end(), "C")?;
            Some(gateway::to_function(address, name, signature))
        }
        // The program only has its address, and it is the same in both.
        None if SAME_DATA.contains(&name) && address != 0 => Some(low(address)),
        _ => native(name),
    }
}

/// Variables that are the same: numbers, or addresses, of which 32-bit code sees the low half.
const SAME_DATA: &[&str] = &[
    "_acmdln",
    "_wcmdln",
    "_fmode",
    "_commode",
    "__argc",
    "_osver",
    "_winver",
    "_winmajor",
    "_winminor",
    "_pctype",
    "_pwctype",
    "__mb_cur_max",
    "_timezone",
    "_daylight",
    "_dstbias",
    "_pgmptr",
    "_wpgmptr",
    "_HUGE",
    "_sys_nerr",
    "__badioinfo",
];

// --- `FILE` ---

/// The ones that are always there, and their size in 32 bits. Most programs only use their address.
const FILES: usize = 20;
const FILE_32: u32 = 32;
const FILE_64: u64 = 48;

/// What a program has instead of a `FILE`: the fields that its macros look at, in the places of 32 bits, and
/// then a `CRITICAL_SECTION`, which some lock by themselves. The buffer always looks empty.
#[repr(C)]
#[derive(Clone, Copy)]
struct File32 {
    next: u32,
    count: i32,
    base: u32,
    flags: u32,
    number: u32,
    other: [u32; 3],
}

/// `_flag` and `_file`, in the 64-bit one.
const FLAGS_64: u64 = 24;
const NUMBER_64: u64 = 28;

/// Those that the program has opened, by the address of the 64-bit one and by its own.
static OPENED: Lock<(BTreeMap<u32, u32>, BTreeMap<u32, u32>)> =
    Lock::new((BTreeMap::new(), BTreeMap::new()));

fn own_files() -> u32 {
    // SAFETY: it has no requirements.
    unsafe { low(call(function(LIBRARY, "__iob_func"), &[])) }
}

fn files() -> u32 {
    static PLACE: Lock<u32> = Lock::new(0);
    let mut place = PLACE.lock();
    if *place == 0 {
        let own = own_files();
        // SAFETY: each one is where the C library has it.
        let all = (0..FILES as u32).map(|index| unsafe { copy_of(own + index * FILE_64 as u32) });
        let all: Vec<File32> = all.collect();
        *place = low(all.leak().as_ptr() as u64);
    }
    *place
}

unsafe fn copy_of(own: u32) -> File32 {
    File32 {
        next: 0,
        count: 0,
        base: 0,
        flags: unsafe { read(own + FLAGS_64 as u32) },
        number: unsafe { read(own + NUMBER_64 as u32) },
        other: [0; 3],
    }
}

/// The one of `msvcrt.dll`, from the one that the program has.
pub fn file(at: u32) -> u64 {
    let start = files();
    let end = start + FILES as u32 * FILE_32;
    if (start..end).contains(&at) {
        return own_files() as u64 + ((at - start) / FILE_32) as u64 * FILE_64;
    }
    OPENED.lock().1.get(&at).map_or(0, |&own| own as u64)
}

/// The one for the program, from that of `msvcrt.dll`. It lasts: the next one that is opened in the same
/// place uses it again.
pub fn file_32(own: u64) -> u32 {
    let (own, start) = (own as u32, own_files());
    if own == 0 {
        return 0;
    }
    if let Some(at) = own.checked_sub(start)
        && at < FILES as u32 * FILE_64 as u32
    {
        return files() + at / FILE_64 as u32 * FILE_32;
    }
    let mut opened = OPENED.lock();
    // SAFETY: it is open.
    let now = unsafe { copy_of(own) };
    if let Some(&at) = opened.0.get(&own) {
        unsafe { write(at, now) };
        return at;
    }
    // `CRITICAL_SECTION`: nobody has it when its count is -1.
    let at = thread::forever((now, [0u32, u32::MAX, 0, 0, 0, 0]));
    opened.0.insert(own, at);
    opened.1.insert(at, own);
    at
}

/// After a call, whether it is at the end or has failed can have changed.
pub fn file_used(own: u64, name: &str) {
    const FLAGS_32: u32 = 12;
    if own == 0 || name.contains("close") {
        return;
    }
    // SAFETY: it is still open.
    unsafe {
        write(
            file_32(own) + FLAGS_32,
            read::<u32>(own as u32 + FLAGS_64 as u32),
        )
    };
}

/// The ones that leave the stream where the first argument says.
unsafe fn open_file(call_: &mut Call) -> u64 {
    unsafe {
        let mut own = 0u64;
        let last = match call_.name.contains("freopen") {
            true => file(call_.argument(3)),
            false => 0,
        };
        let at = &raw mut own as u64;
        let result = call(call_.target, &[at, call_.signed(1), call_.signed(2), last]);
        gateway::give(call_.argument(0), file_32((&raw const own).read_volatile()));
        result
    }
}

unsafe fn temporary_file(call_: &mut Call) -> u64 {
    file_32(unsafe { call(call_.target, &[]) }) as u64
}

unsafe fn iob(_call: &mut Call) -> u64 {
    files() as u64
}

unsafe fn iob_at(call: &mut Call) -> u64 {
    (files() + call.argument(0) * FILE_32) as u64
}

// --- Variables with lists of texts ---

/// Each one, the function that says where the 64-bit one is, and the address for the program.
static CELLS: Lock<Option<&'static mut [u32; 6]>> = Lock::new(None);
const CELL_NAMES: [(&str, &str); 6] = [
    ("__argv", "__p___argv"),
    ("__wargv", "__p___wargv"),
    ("_environ", "__p__environ"),
    ("_wenviron", "__p__wenviron"),
    ("__initenv", "__p___initenv"),
    ("__winitenv", "__p___winitenv"),
];

fn cell(index: usize) -> u32 {
    let mut cells = CELLS.lock();
    let cells = cells.get_or_insert_with(|| alloc::boxed::Box::leak(Default::default()));
    low(cells.as_ptr() as u64) + index as u32 * 4
}

/// A list of addresses that ends in zero, for 32-bit code.
unsafe fn narrow_list(from: u64) -> u32 {
    if from == 0 {
        return 0;
    }
    let from = from as *const u64;
    let all = (0..).map(|index| unsafe { *from.add(index) as u32 });
    let mut list: Vec<u32> = all.take_while(|&one| one != 0).collect();
    list.push(0);
    low(list.leak().as_ptr() as u64)
}

/// Copies to the variables what `msvcrt.dll` has in its own.
unsafe fn refresh() {
    for (index, (_, getter)) in CELL_NAMES.iter().enumerate() {
        unsafe {
            let own = call(function(LIBRARY, getter), &[]) as *const u64;
            if !own.is_null() {
                write(cell(index), narrow_list(*own));
            }
        }
    }
}

fn data(name: &str) -> Option<u32> {
    if let Some(index) = CELL_NAMES.iter().position(|one| one.0 == name) {
        return Some(cell(index));
    }
    match name {
        "_iob" => Some(files()),
        "_adjust_fdiv" => Some(thread::forever(0u32)),
        "_tzname" => {
            // The program only has its address.
            unsafe { refresh_zone() };
            Some(ZONE_NAMES.0.get() as u64 as u32)
        }
        // From the character before the first one.
        "_ctype" => match function(LIBRARY, "_pctype") {
            0 => None,
            at => Some(unsafe { *(at as *const u64) } as u32 - 2),
        },
        "_mbctype" => Some(MULTIBYTE.0.get() as u64 as u32),
        // A list of addresses.
        "_sys_errlist" | "__pioinfo" => {
            let (own, count) = match name {
                "__pioinfo" => (function(LIBRARY, "__pioinfo"), 64),
                _ => (function(LIBRARY, "_sys_errlist"), 44),
            };
            if own == 0 {
                return None;
            }
            let own = own as *const u64;
            let all = (0..count).map(|index| unsafe { *own.add(index) as u32 });
            Some(low(all.collect::<Vec<_>>().leak().as_ptr() as u64))
        }
        _ => None,
    }
}

/// Something that the program sees and can change.
struct Shared<T>(core::cell::UnsafeCell<T>);

// SAFETY: it is only given its address; whoever uses it is the program.
unsafe impl<T> Sync for Shared<T> {}

static ZONE_NAMES: Shared<[u32; 2]> = Shared(core::cell::UnsafeCell::new([0; 2]));
/// Which bytes start a character of two: in the encodings that windrost has, none.
static MULTIBYTE: Shared<[u8; 257]> = Shared(core::cell::UnsafeCell::new([0; 257]));

unsafe fn refresh_zone() {
    unsafe {
        let own = call(function(LIBRARY, "__tzname"), &[]) as *const [u64; 2];
        if !own.is_null() {
            *ZONE_NAMES.0.get() = (*own).map(|one| one as u32);
        }
    }
}

unsafe fn zone_names(_: &mut Call) -> u64 {
    unsafe { refresh_zone() };
    ZONE_NAMES.0.get() as u64
}

/// The functions that only say where a variable is.
unsafe fn variable(call: &mut Call) -> u64 {
    let name = match call.name {
        "__p__pctype" => return function(LIBRARY, "_pctype"),
        "__sys_nerr" => return function(LIBRARY, "_sys_nerr"),
        "__p__mbctype" => "_mbctype",
        _ => "_sys_errlist",
    };
    static LIST: Lock<u32> = Lock::new(0);
    if name == "_mbctype" {
        return data(name).unwrap_or(0) as u64;
    }
    let mut list = LIST.lock();
    if *list == 0 {
        *list = data(name).unwrap_or(0);
    }
    *list as u64
}

/// The name of the language of each category, or zero.
unsafe fn locale_names(call_: &mut Call) -> u64 {
    static KNOWN: Lock<BTreeMap<u64, u32>> = Lock::new(BTreeMap::new());
    unsafe {
        let own = call(call_.target, &[]);
        let mut known = KNOWN.lock();
        let names = || thread::forever((*(own as *const [u64; 6])).map(|one| one as u32));
        *known.entry(own).or_insert_with(names) as u64
    }
}

/// `_spawnv(mode, program, arguments, environment)`, and those of its family: without `mode` they are of
/// `_exec...`, and those with `l` have the arguments one after another, up to a zero.
unsafe fn start_program(call_: &mut Call) -> u64 {
    let is_wide = call_.name.starts_with("_w");
    let rest = call_.name.trim_start_matches(['_', 'w']);
    let (kind, first) = match rest.strip_prefix("spawn") {
        Some(kind) => (kind, 1),
        None => (&rest[4..], 0),
    };
    let widen = |at: u32| {
        let all = (at..)
            .step_by(4)
            .map(|at| unsafe { read::<u32>(at) } as u64);
        let mut list: Vec<u64> = all.take_while(|&one| one != 0).collect();
        list.push(0);
        list
    };
    let has_environment = kind.ends_with('e');
    let (arguments, environment) = match kind.starts_with('l') {
        true => {
            let list = widen(call_.place(first + 1));
            let after = first + 1 + list.len();
            (
                list,
                if has_environment {
                    call_.argument(after)
                } else {
                    0
                },
            )
        }
        false => {
            let environment = match has_environment {
                true => call_.argument(first + 2),
                false => 0,
            };
            (widen(call_.argument(first + 1)), environment)
        }
    };
    let environment = (environment != 0).then(|| widen(environment));
    let target = match (is_wide, kind.contains('p')) {
        (false, false) => "_spawnve",
        (false, true) => "_spawnvpe",
        (true, false) => "_wspawnve",
        (true, true) => "_wspawnvpe",
    };
    const OVERLAY: u64 = 2;
    let mode = if first == 1 { call_.signed(0) } else { OVERLAY };
    let program = call_.argument(first) as u64;
    let environment = environment.as_ref().map_or(0, |list| list.as_ptr() as u64);
    let all = [mode, program, arguments.as_ptr() as u64, environment];
    unsafe { call(function(LIBRARY, target), &all) }
}

unsafe fn cell_of(call: &mut Call) -> u64 {
    let index = CELL_NAMES
        .iter()
        .position(|one| one.1 == call.name)
        .unwrap_or(0);
    unsafe {
        if read::<u32>(cell(index)) == 0 {
            refresh();
        }
    }
    cell(index) as u64
}

unsafe fn environment(call_: &mut Call) -> u64 {
    unsafe { narrow_list(call(call_.target, &[])) as u64 }
}

/// `__getmainargs(count, arguments, environment, wildcards, new mode)`.
unsafe fn main_arguments(call_: &mut Call) -> u64 {
    let (mut count, mut arguments, mut environment) = (0i32, 0u64, 0u64);
    unsafe {
        let places = [
            &raw mut count as u64,
            &raw mut arguments as u64,
            &raw mut environment as u64,
            call_.argument(3) as u64,
            call_.argument(4) as u64,
        ];
        let result = call(call_.target, &places);
        refresh();
        let wide = call_.name == "__wgetmainargs";
        give(call_.argument(0), (&raw const count).read_volatile());
        give(call_.argument(1), read::<u32>(cell(wide as usize)));
        give(call_.argument(2), read::<u32>(cell(2 + wide as usize)));
        result
    }
}

// --- Start and end ---

unsafe fn initterm(call: &mut Call) -> u64 {
    let (start, end) = (call.argument(0), call.argument(1));
    for at in (start..end).step_by(4) {
        unsafe {
            let function = read::<u32>(at);
            if function != 0 {
                let result = call_32(function, &[]) as u32;
                if result != 0 && call.name == "_initterm_e" {
                    return result as u64;
                }
            }
        }
    }
    0
}

unsafe fn nothing(_call: &mut Call) -> u64 {
    0
}

/// `__dllonexit(function, start, end)`.
unsafe fn dll_on_exit(call_: &mut Call) -> u64 {
    unsafe {
        let (start, end) = (call_.argument(1), call_.argument(2));
        let (from, to) = (read::<u32>(start), read::<u32>(end));
        let size = to - from;
        let new = call(
            function(LIBRARY, "realloc"),
            &[from as u64, size as u64 + 4],
        ) as u32;
        if new == 0 {
            return 0;
        }
        write(new + size, call_.argument(0));
        write(start, new);
        write(end, new + size + 4);
        call_.argument(0) as u64
    }
}

/// `_onexit_table_t`: first, last and end of the room. Here there is never room left over.
unsafe fn start_exit_table(call: &mut Call) -> u64 {
    unsafe { give(call.argument(0), [0u32; 3]) };
    0
}

unsafe fn add_to_exit_table(call_: &mut Call) -> u64 {
    unsafe {
        let table = call_.argument(0);
        let [start, end, _] = read::<[u32; 3]>(table);
        let size = end - start;
        let new = call(
            function(LIBRARY, "realloc"),
            &[start as u64, size as u64 + 4],
        ) as u32;
        if new == 0 {
            return u32::MAX as u64;
        }
        write(new + size, call_.argument(1));
        write(table, [new, new + size + 4, new + size + 4]);
    }
    0
}

unsafe fn run_exit_table(call_: &mut Call) -> u64 {
    unsafe {
        let table = call_.argument(0);
        let [start, end, _] = read::<[u32; 3]>(table);
        for at in (start..end).step_by(4).rev() {
            call_32(read(at), &[]);
        }
        call(function(LIBRARY, "free"), &[start as u64]);
        write(table, [0u32; 3]);
    }
    0
}

/// `struct lconv`: ten texts, eight numbers of one byte and, in the new library, eight more texts.
unsafe fn locale(call_: &mut Call) -> u64 {
    unsafe {
        let own = call(call_.target, &[]) as *const u64;
        let mut new = [0u32; 20];
        for (index, one) in new[..10].iter_mut().enumerate() {
            *one = *own.add(index) as u32;
        }
        let numbers = *own.add(10);
        (new[10], new[11]) = (numbers as u32, (numbers >> 32) as u32);
        static LAST: Lock<([u32; 12], u32)> = Lock::new(([0; 12], 0));
        let mut last = LAST.lock();
        if last.1 == 0 || last.0 != new[..12] {
            last.0.copy_from_slice(&new[..12]);
            last.1 = thread::forever(new);
        }
        last.1 as u64
    }
}

/// `__std_exception_data`: a text and whether it has to be freed.
unsafe fn exception_copy(call_: &mut Call) -> u64 {
    unsafe {
        let (from, to) = (call_.argument(0), call_.argument(1));
        let [text, is_own] = read::<[u32; 2]>(from);
        let copy = match text != 0 && is_own as u8 != 0 {
            true => call(function(LIBRARY, "_strdup"), &[text as u64]) as u32,
            false => text,
        };
        write(to, [copy, (is_own as u8 != 0 && copy != 0) as u32]);
    }
    0
}

unsafe fn exception_destroy(call_: &mut Call) -> u64 {
    unsafe {
        let at = call_.argument(0);
        let [text, is_own] = read::<[u32; 2]>(at);
        if is_own as u8 != 0 {
            call(function(LIBRARY, "free"), &[text as u64]);
        }
        write(at, [0u32; 2]);
    }
    0
}

/// It leaves its two results where the first argument says.
unsafe fn divide_long(call: &mut Call) -> u64 {
    const DIVISION_BY_ZERO: u32 = 534;
    let (from, by) = (call.long(1) as i64, call.long(3) as i64);
    if by == 0 {
        return fail(DIVISION_BY_ZERO);
    }
    let both = [from.wrapping_div(by), from.wrapping_rem(by)];
    unsafe { write(call.argument(0), both) };
    call.argument(0) as u64
}

/// `_findfirst(pattern, data)` and `_findnext(search, data)`, whose times have 32 bits here.
unsafe fn find(call_: &mut Call) -> u64 {
    /// Attributes, creation, access, writing, size and name.
    const NAME_32: u32 = 20;
    const NAME_64: usize = 36;
    let (other, unit) = match call_.name {
        "_findfirst" => ("_findfirst64i32", 1),
        "_findnext" => ("_findnext64i32", 1),
        "_wfindfirst" => ("_wfindfirst64i32", 2),
        _ => ("_wfindnext64i32", 2),
    };
    unsafe {
        let mut own = [0u64; 72];
        let at = low(own.as_mut_ptr() as u64);
        let arguments = [call_.signed(0), at as u64];
        let result = call(function(LIBRARY, other), &arguments);
        if result as i32 != -1 {
            let to = call_.argument(1);
            write(to, read::<u32>(at));
            for index in 0..3 {
                write(to + 4 + index * 4, read::<u32>(at + 8 + index * 8));
            }
            write(to + 16, read::<u32>(at + 32));
            let from = (at as usize + NAME_64) as *const u8;
            let to = (to + NAME_32) as u64 as *mut u8;
            to.copy_from_nonoverlapping(from, 260 * unit);
        }
        result
    }
}
