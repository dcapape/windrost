#!/usr/bin/env python3
"""What the x64 programs of the apps ask of the system and windrost does not have, without running them.
Usage: imports.py <target/survey> <folder with the DLLs of windrost> [slug]...
Writes <target/survey>/missing.json and says the most wanted ones."""
import collections, json, pathlib, re, struct, sys

def pe(path):
    """Sections and directories of an x64 program, or None."""
    data = path.read_bytes()
    if data[:2] != b"MZ" or len(data) < 64: return None
    at = struct.unpack_from("<I", data, 60)[0]
    if data[at:at + 4] != b"PE\0\0" or struct.unpack_from("<H", data, at + 4)[0] != 0x8664: return None
    count, optional = struct.unpack_from("<H", data, at + 6)[0], struct.unpack_from("<H", data, at + 20)[0]
    directories = [struct.unpack_from("<II", data, at + 24 + 112 + 8 * i) for i in range(16)]
    sections = [struct.unpack_from("<IIII", data, at + 24 + optional + 40 * i + 8) for i in range(count)]
    def offset(rva):
        for size, start, raw_size, raw in sections:
            if start <= rva < start + max(size, raw_size): return rva - start + raw
        raise ValueError
    def text(rva):
        begin = offset(rva); return data[begin:data.index(b"\0", begin)].decode("latin1")
    return data, directories, offset, text

def exports(path):
    image = pe(path)
    if not image or not image[1][0][0]: return set()
    data, directories, offset, text = image
    base, functions, names, f, n, o = struct.unpack_from("<IIIIII", data, offset(directories[0][0]) + 16)
    found = {text(struct.unpack_from("<I", data, offset(n) + 4 * i)[0]) for i in range(names)}
    return found | {f"#{base + i}" for i in range(functions) if struct.unpack_from("<I", data, offset(f) + 4 * i)[0]}

def imports(image):
    data, directories, offset, text = image
    for index, step, name_at, table_at, late in ((1, 20, 12, 0, False), (13, 32, 4, 16, True)):
        rva = directories[index][0]
        if not rva: continue
        at = offset(rva)
        while (name := struct.unpack_from("<I", data, at + name_at)[0]):
            table = struct.unpack_from("<I", data, at + table_at)[0] or struct.unpack_from("<I", data, at + 16)[0]
            library, entry = text(name).lower(), offset(table)
            while (value := struct.unpack_from("<Q", data, entry)[0]):
                yield library, f"#{value & 0xFFFF}" if value >> 63 else text((value & 0x7FFFFFFF) + 2), late
                entry += 8
            at += step

# The rules of usuario/ntdll/src/loader.rs and comun/src/libraries.rs, read from there.
root = pathlib.Path(__file__).resolve().parent.parent
loader = (root / "usuario/ntdll/src/loader.rs").read_text()
libraries = (root / "comun/src/libraries.rs").read_text()
stand_ins, elsewhere = (dict(re.findall(r'\("([^"]+)", "([^"]+)"\)', part)) for part in libraries.split("pub const ELSEWHERE"))
body = loader[loader.index("if is(KERNEL_BASE) ||") - 400:]
body = re.sub(r"//.*", "", body[:body.index("\n}\n")]).replace("KERNEL_BASE", '"kernelbase.dll"').replace("CPP_LIBRARY", '"msvcp140.dll"')
rules = []
for condition, answer in re.findall(r"if (.*?)\{\s*Some\((\"[^\"]+\")\)", body, re.S):
    condition = condition.rsplit("if ", 1)[-1]
    rules.append((re.findall(r'"([^"]+)"', condition), answer.strip('"')))

def home(library):
    for texts, answer in rules:
        if any(library == t or (not t.endswith((".dll", ".drv")) and library.startswith(t)) for t in texts): return answer
    return library

def main():
    base, system = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
    ours = {p.name.lower(): exports(p) for p in system.glob("*.dll")}
    extra = {"d3d11.dll", "dxgi.dll", "d3d9.dll", "d3d8.dll", "d3d10core.dll", "vulkan-1.dll", "d3d10.dll", "d3d10_1.dll"}  # of others
    wanted, result = collections.defaultdict(set), {}
    slugs = sys.argv[3:] or [p.parent.name for p in base.glob("apps/*/x")]
    for slug in slugs:
        missing = collections.defaultdict(set)
        files = [p for p in (base / "apps" / slug / "x").rglob("*") if p.is_file() and not p.is_symlink()]
        brought = {p.name.lower() for p in files}
        for path in files:
            try:
                if path.stat().st_size > 400 << 20 or open(path, "rb").read(2) != b"MZ" or not (image := pe(path)): continue
                for library, function, late in imports(image):
                    if library in brought or library in extra: continue
                    real = home(library)
                    have = ours.get(real)
                    if have is None: have = ours.get(stand_ins.get(library, ""), None)
                    if have is None: missing[library + " (whole)"].add(path.name); continue
                    if function in have or function in ours.get(elsewhere.get(real, ""), ()): continue
                    missing[f"{library}!{function}"].add(path.name)
            except (ValueError, struct.error, OSError, IndexError): continue
        result[slug] = {k: sorted(v)[:4] for k, v in sorted(missing.items())}
        for k in missing: wanted[k].add(slug)
    (base / "missing.json").write_text(json.dumps(result, indent=1))
    for k, v in sorted(wanted.items(), key=lambda kv: (-len(kv[1]), kv[0]))[:150]: print(len(v), k, ",".join(sorted(v)[:7]), sep="\t")

if __name__ == "__main__": main()
