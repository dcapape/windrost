#!/usr/bin/env python3
"""Writes `src/signatures.txt`: what each Windows function takes, and where the fields of its structures are
in 32 and in 64 bits. It comes from the `windows-sys` crate, which has them all.

    python3 usuario/wow64/generate.py <folder of windows-sys>

`cargo fetch` leaves it in `~/.cargo/registry/src`. Only the functions that windrost has are written: it has
to be run again when some are added. `src/signatures.rs` says how the file is read.
"""

import pathlib
import re
import sys

LIBRARIES = """kernel32 advapi32 user32 gdi32 ntdll shell32 shlwapi ole32 oleaut32 comctl32 comdlg32 version
winmm ws2_32 mswsock psapi userenv bcrypt iphlpapi msimg32 crypt32 imm32 uxtheme dwmapi wininet winhttp netapi32
secur32 dbghelp imagehlp powrprof rpcrt4 wtsapi32 api-ms-win-core-synch-l1-2-0 shcore urlmon setupapi cfgmgr32
mpr dnsapi bcryptprimitives api-ms-win-core-file-fromapp-l1-1-0 winspool usp10 pdh normaliz d3d9 d3d10 d3d11 d3d12
dxgi ddraw dsound dinput8 xinput1_4 avifil32 avicap32 msvfw32 msacm32 msi oleacc rstrtmgr wevtapi wldap32 lz32 hid
tdh uiautomationcore cabinet dwrite d2d1 wlanapi credui wintrust cryptui authz traffic ktmw32 cldapi
xaudio2_8""".split()

ROOT = pathlib.Path(__file__).resolve().parents[2]
PRIMITIVES = {"u8": 1, "i8": 1, "bool": 1, "u16": 2, "i16": 2, "u32": 4, "i32": 4, "f32": 4, "u64": 8, "i64": 8,
              "f64": 8, "char": 4}
NAMED = {"BOOL": "i32", "BOOLEAN": "u8", "HRESULT": "i32", "PCWSTR": "*const u16", "PWSTR": "*mut u16",
         "PCSTR": "*const u8", "PSTR": "*mut u8", "BSTR": "*const u16", "GUID": "GUID", "c_void": "c_void"}
# What `src/special.rs` converts knowing more than its fields.
OWN = {"OVERLAPPED": "o", "PSECURITY_DESCRIPTOR": "e"}
# Lists: the parameter and the one that says how many there are.
LISTS = {"GetQueuedCompletionStatusEx": (1, 2), "WaitForMultipleObjects": (1, 0), "WaitForMultipleObjectsEx": (1, 0), "MsgWaitForMultipleObjects": (1, 0),
         "MsgWaitForMultipleObjectsEx": (1, 0), "WSAWaitForMultipleEvents": (1, 0), "SendInput": (1, 0),
         "WSASend": (1, 2), "WSARecv": (1, 2), "WSASendTo": (1, 2), "WSARecvFrom": (1, 2)}

# The structure and the parameter that says how much it takes up.
SIZES = {"VirtualQuery": (1, 2), "VirtualQueryEx": (2, 3), "GetProcessMemoryInfo": (1, 2),
         "K32GetProcessMemoryInfo": (1, 2), "SHGetFileInfoW": (2, 3), "SHGetFileInfoA": (2, 3),
         "GetModuleInformation": (2, 3), "K32GetModuleInformation": (2, 3), "GetPerformanceInfo": (0, 1),
         "K32GetPerformanceInfo": (0, 1), "SendInput": (1, 2), "RegisterRawInputDevices": (0, 2)}
# Structures that go in window messages, which no function mentions.
IN_MESSAGES = """CREATESTRUCTW CWPSTRUCT CWPRETSTRUCT MOUSEHOOKSTRUCT MDICREATESTRUCTW WINDOWPOS DRAWITEMSTRUCT MEASUREITEMSTRUCT DELETEITEMSTRUCT
COMPAREITEMSTRUCT COPYDATASTRUCT HELPINFO MDINEXTMENU MSG NMHDR LVITEMW LVCOLUMNW LVFINDINFOW LVHITTESTINFO TVITEMW
TVITEMEXW TVINSERTSTRUCTW TVHITTESTINFO TVSORTCB HDITEMW HDLAYOUT HDHITTESTINFO TCITEMW TCHITTESTINFO TBBUTTON
TBBUTTONINFOW TBADDBITMAP TBREPLACEBITMAP TTTOOLINFOW TTHITTESTINFOW REBARINFO REBARBANDINFOW NMLISTVIEW
NMITEMACTIVATE NMLVDISPINFOW NMLVCUSTOMDRAW NMLVKEYDOWN NMLVFINDITEMW NMLVGETINFOTIPW NMLVCACHEHINT NMLVODSTATECHANGE
NMTREEVIEWW NMTVDISPINFOW NMTVCUSTOMDRAW NMTVKEYDOWN NMTVGETINFOTIPW NMHEADERW NMCUSTOMDRAW NMTBCUSTOMDRAW NMTOOLBARW
NMTBGETINFOTIPW NMTTDISPINFOW NMTTCUSTOMDRAW NMUPDOWN NMMOUSE NMKEY NMCHAR NMLINK NMTCKEYDOWN NMDATETIMECHANGE NMSELCHANGE
NMDAYSTATE NMREBARCHILDSIZE NMREBARAUTOBREAK NMREBAR NMOBJECTNOTIFY NMIPADDRESS CHARRANGE TEXTRANGEW FINDTEXTW FINDTEXTEXW
FORMATRANGE EDITSTREAM ENLINK MSGFILTER SELCHANGE REQRESIZE ENPROTECTED EDITBALLOONTIP COMBOBOXINFO COMBOBOXEXITEMW
NMCOMBOBOXEXW PBRANGE BUTTON_IMAGELIST PSHNOTIFY PROPSHEETPAGEW BITMAP DIBSECTION""".split()

aliases, callbacks, structures, constants, functions = {}, {}, {}, {}, {}


def strip(kind):
    """Without the modules, which are written with spaces in between."""
    kind = re.sub(r"(?:\b\w+\s*|(?<=\* mut )|(?<=\* const ))::\s*(?:\w+\s*::\s*)*", "", kind).strip()
    # That is how it writes what is an interface.
    return re.sub(r"\* (?:mut|const) c_void", "INTERFACE", kind)


def split(text):
    """By commas that are not inside anything."""
    parts, depth, last = [], 0, ""
    for c in text.replace("->", "\x01"):
        depth += (c in "([<{") - (c in ")]>}")
        if c == "," and depth == 0:
            parts.append(last)
            last = ""
        else:
            last += c
    parts.append(last)
    return [part.replace("\x01", "->").strip() for part in parts if part.strip()]


def signature(text):
    """The types of `(a: T, ...) -> R`."""
    depth = 0
    for end, c in enumerate(text):
        depth += (c == "(") - (c == ")")
        if depth == 0:
            break
    arguments = [strip(part.split(":", 1)[1]) for part in split(text[1:end]) if ":" in part]
    result = text[end + 1:].strip()
    return arguments, strip(result[2:]) if result.startswith("->") else "()"


def read(source):
    text = source.read_text()
    for found in re.finditer(r'link!\("([^"]+)"\s+"(\w+)"(?:\s+"[^"]*")?\s+fn (\w+)(\(.*)\);', text):
        library, convention, name, rest = found.groups()
        if library.rsplit(".", 1)[0].lower() in LIBRARIES and "..." not in rest:
            functions[name] = (convention, *signature(rest))
    for name, kind in re.findall(r"pub type (\w+) = (.*?);\n", text):
        found = re.search(r'extern "(?:system|C)" fn(\(.*)>$', kind)
        if found:
            callbacks[name] = signature(found[1])
        else:
            aliases.setdefault(name, strip(kind))
    for name, kind, value in re.findall(r"pub const (\w+): ([^=]+) = (\w+);", text):
        number = re.match(r"(\d+)(?:u32|i32|usize)?$", value)
        if number:
            constants.setdefault(name, int(number[1]))
    for found in re.finditer(r"((?:#\[[^\n]*\]\n)+)pub (struct|union) (\w+)(?: \{\n(.*?)\n\}|;|\((.*?)\);)", text, re.S):
        marks, shape, name, body, single = found.groups()
        packed = re.search(r"packed\((\d+)\)", marks)
        fields = [(field, strip(kind)) for field, kind in re.findall(r"pub (?:r#)?(\w+): (.*?),\n", (body or "") + "\n")]
        where = {64, 32}
        if "target_arch" in marks:
            where = ({64} if "x86_64" in marks else set()) | ({32} if re.search(r'"x86"', marks) else set())
        for bits in where:
            structures.setdefault((name, bits), (shape, int(packed[1]) if packed else 16, fields))


class Unknown(Exception):
    pass


class Unlike(Exception):
    """A structure that has other fields in each one, like that of the registers."""


def resolve(kind):
    for _ in range(20):
        if kind in OWN or kind in callbacks:
            return kind
        new = NAMED.get(kind) or aliases.get(kind, kind)
        if new == kind:
            break
        kind = new
    return kind


def measure(kind, bits):
    """Size and alignment."""
    kind = resolve(kind)
    if kind in PRIMITIVES:
        return PRIMITIVES[kind], PRIMITIVES[kind]
    if kind == "GUID":
        return 16, 4
    if kind.startswith("*") or kind in ("usize", "isize", "PSECURITY_DESCRIPTOR", "INTERFACE") or kind in callbacks or "fn" in kind:
        return bits // 8, bits // 8
    if kind.startswith("["):
        element, count = array(kind)
        size, align = measure(element, bits)
        return size * count, align
    size, align, _ = layout(kind, bits)
    return size, align


def array(kind):
    element, count = re.match(r"\[(.*);\s*(.*)\]$", kind).groups()
    count = re.sub(r" as usize|_usize|usize", "", count).strip()
    return element.strip(), int(count) if count.isdigit() else constants[count]


def layout(name, bits):
    found = structures.get((name, bits))
    if found is None:
        raise Unknown(name)
    shape, packed, fields = found
    at, most, places = 0, 1, []
    for field, kind in fields:
        size, align = measure(kind, bits)
        align = min(align, packed)
        most = max(most, align)
        if shape == "union":
            places.append((field, kind, 0))
            at = max(at, size)
        else:
            at = (at + align - 1) // align * align
            places.append((field, kind, at))
            at += size
    return (at + most - 1) // most * most, most, places


def steps(kind, at32, at64, output):
    """How to take a field from one layout to the other."""
    # What is less than zero stays so: no address goes beyond 2 GB, and there are handles that are -1.
    kind = "isize" if kind == "WPARAM" else resolve(kind)
    if kind in callbacks:
        output.append(("c" + callback(kind), at32, at64, 4))
    elif kind in PRIMITIVES or kind == "GUID":
        output.append(("b", at32, at64, measure(kind, 32)[0]))
    elif kind == "PSECURITY_DESCRIPTOR":
        output.append(("e", at32, at64, 4))
    elif kind == "STARTED":
        output.append(("o", at32, at64, 4))
    elif kind == "NAME":
        output.append(("n", at32, at64, 4))
    elif kind == "usize":
        output.append(("z", at32, at64, 4))
    elif kind.startswith("*") or kind in ("isize", "INTERFACE") or "fn" in kind:
        output.append(("i", at32, at64, 4))
    elif kind.startswith("["):
        element, count = array(kind)
        (size32, _), (size64, _) = measure(element, 32), measure(element, 64)
        for index in range(count):
            steps(element, at32 + index * size32, at64 + index * size64, output)
    else:
        (_, _, places32), (_, _, places64) = layout(kind, 32), layout(kind, 64)
        if kind == "VARIANT":
            output.append(("v", at32, at64, 16))
            return
        if structures[kind, 64][0] == "union":
            # If the same bytes do for both, they are copied. Otherwise, the largest one.
            if measure(kind, 32)[0] == measure(kind, 64)[0]:
                output.append(("b", at32, at64, measure(kind, 32)[0]))
                return
            best = max(range(len(places32)), key=lambda index: measure(places32[index][1], 32)[0])
            places32, places64 = [places32[best]], [places64[best]]
        places64 = {field: at for field, _, at in places64}
        if any(field not in places64 for field, _, _ in places32):
            raise Unlike(kind)
        for field, inner, at in places32:
            # Here it is an address like any other.
            if field in ("lpSecurityDescriptor", "SecurityDescriptor"):
                inner = "PSECURITY_DESCRIPTOR"
            # The address of a `UNICODE_STRING`, which has another one inside.
            inner = "NAME" if field == "ObjectName" else inner
            inner = "STARTED" if field == "lpOverlapped" else inner
            steps(inner, at32 + at, at64 + places64[field], output)


def differs(kind):
    """Whether a structure is not the same in both."""
    kind = resolve(kind)
    if kind in PRIMITIVES or kind in ("GUID", "c_void"):
        return False
    if kind.startswith("["):
        return differs(array(kind)[0])
    if kind.startswith("*") or kind in callbacks or kind in ("usize", "isize", "INTERFACE", *OWN) or "fn" in kind:
        return True
    output = []
    steps(kind, 0, 0, output)
    return measure(kind, 32) != measure(kind, 64) or any(step[0] != "b" for step in output)


used_structures, used_callbacks = {}, {}


def structure(name):
    if name not in used_structures:
        output = []
        steps(name, 0, 0, output)
        used_structures[name] = ""
        merged = []
        for step in output:
            last = merged[-1] if merged else None
            if last and last[0] == step[0] == "b" and last[1] + last[3] == step[1] and last[2] + last[3] == step[2]:
                merged[-1] = ("b", last[1], last[2], last[3] + step[3])
            else:
                merged.append(step)
        fields = structures[name, 64][2]
        # Those that start with their own size.
        sized = fields and re.match(r"(cb|cbSize|dwSize|lStructSize|nLength|nSize|Size|dwLength|cbStruct|cbStructSize"
                                    r"|uSize|SizeOfStruct|dwStructSize)$", fields[0][0])
        sizes = [measure(name, bits)[0] for bits in (32, 64)]
        parts = [f"{kind[0]}{a},{b},{kind[1:] or size}" for kind, a, b, size in merged]
        used_structures[name] = " ".join([*map(str, sizes), "1" if sized else "0", *parts])
    return name


def callback(name):
    if name not in used_callbacks:
        used_callbacks[name] = ""
        used_callbacks[name] = codes(*callbacks[name])
    return name


def code(kind, is_result=False):
    kind = resolve(kind)
    if kind in ("()", "!"):
        return "-"
    if kind in callbacks:
        return "c" + callback(kind)
    if kind == "INTERFACE":
        return "i" if is_result else "x"
    if kind == "PSECURITY_DESCRIPTOR":
        return "e"
    if kind == "f32" or kind == "f64":
        return {"f32": "f", "f64": "d"}[kind]
    if kind in ("u64", "i64"):
        return "q"
    if kind == "usize" or kind in PRIMITIVES:
        return "i" if kind in ("i32", "i16", "i8") else "u"
    if kind == "isize":
        return "i"
    if not kind.startswith("*"):
        size32, size64 = measure(kind, 32)[0], measure(kind, 64)[0]
        fields = structures.get((kind, 64), (0, 0, []))[2]
        if len(fields) == 1:
            return code(fields[0][1], is_result)
        if is_result and size32 == size64 and size32 in (4, 8):
            return "u" if size32 == 4 else "q"
        if is_result or differs(kind):
            raise Unknown(kind)
        return f"w{size64}"
    if is_result:
        return "i"
    found = re.match(r"\*(mut|const) (.*)$", kind)
    if not found:
        raise Unknown(kind)
    mutable, inner = found[1], resolve(found[2])
    if inner == "INTERFACE":
        return "y"
    if inner == "OVERLAPPED":
        return "o"
    if inner in callbacks or inner == "usize" or inner == "isize" or inner.startswith("*") or inner in OWN:
        kind = "z" if inner == "usize" else "i"
        return kind.upper() + ("m" if mutable == "mut" else "k")
    try:
        if not differs(inner):
            return "i"
    except Unknown:
        return "i"
    return ("m" if mutable == "mut" else "k") + structure(inner)


def codes(arguments, result):
    parts = [code(result, True)]
    for index, argument in enumerate(arguments):
        # The identifier of an interface and where to leave it. 32-bit code could not use it.
        if index and resolve(arguments[index - 1]) == "*const GUID" and argument == "*mut *mut c_void":
            parts.append("y")
            continue
        # A number that often is an address or a handle, or less than zero.
        parts.append("i" if argument == "WPARAM" else code(argument))
    return " ".join(parts)


def main():
    for source in sorted(pathlib.Path(sys.argv[1]).glob("src/Windows/**/mod.rs")):
        read(source)
    # It is the name of a parameter of thousands of functions, and never what it points to.
    ours = set()
    for source in ROOT.glob("usuario/**/*.rs"):
        if "wow64" not in source.parts:
            ours.update(re.findall(r"\b[A-Za-z_]\w+\b", source.read_text()))
    lines, left_out = [], []
    for name, (convention, arguments, result) in functions.items():
        if name not in ours:
            continue
        try:
            text = codes(arguments, result)
        except (Unknown, Unlike, KeyError) as error:
            left_out.append(f"{name} ({error})")
            continue
        if name in LISTS:
            parts = text.split(" ")
            which, count = LISTS[name]
            old = parts[1 + which]
            element = "i" if old[0] == "I" else structure(old[1:])
            parts[1 + which] = f"a{count},{element}"
            text = " ".join(parts)
        if name in SIZES:
            parts = text.split(" ")
            which, size = SIZES[name]
            parts[1 + size] = f"l{parts[1 + which].lstrip('mk').split(',')[-1]}"
            text = " ".join(parts)
        kind = "C" if convention == "C" else "H" if result == "HRESULT" else "S"
        lines.append(f"F:{name} {kind} {text}")
    for name in IN_MESSAGES:
        try:
            structure(name)
        except Unknown as error:
            left_out.append(f"{name} ({error})")
            used_structures.pop(name, None)
    lines += [f"S:{name} {text}" for name, text in used_structures.items()]
    lines += [f"C:{name} {text}" for name, text in used_callbacks.items()]
    target = ROOT / "usuario/wow64/src/signatures.txt"
    target.write_text("\n".join(sorted(lines, key=str.encode)) + "\n", newline="\n")
    print(f"{len(lines)} lines in {target}. Left out: {len(left_out)}", file=sys.stderr)
    print("\n".join(left_out))


main()
