#!/usr/bin/env python3
"""Shows tables of an .msi, without installing it: msi.py <file.msi> <table>... It reads the format that
Microsoft describes, with 7-Zip for the container."""
import pathlib, struct, subprocess, sys, tempfile

CHARS = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz._!"
def encode(name):
    out, i = "\u4840", 0
    while i < len(name):
        a = CHARS.index(name[i])
        if i + 1 < len(name): out += chr(0x3800 + a + (CHARS.index(name[i + 1]) << 6)); i += 2
        else: out += chr(0x4800 + a); i += 1
    return out

def tables(path, wanted):
    with tempfile.TemporaryDirectory() as folder:
        subprocess.run(["7z", "x", "-y", "-tCompound", f"-o{folder}", path, "-i!*StringPool*", "-i!*StringData*", "-i!*_Columns*", "-i!*_Tables*", *[f"-i!*{t}*" for t in wanted]], capture_output=True)
        files = {p.name.lstrip("!"): p.read_bytes() for p in pathlib.Path(folder).rglob("*") if p.is_file()}
    pool, data = files["_StringPool"], files["_StringData"]
    page, wide = struct.unpack_from("<HH", pool); size = 3 if wide & 0x8000 else 2
    strings, at, i = [""], 0, 4
    while i < len(pool):
        length, uses = struct.unpack_from("<HH", pool, i); i += 4
        if length == 0 and uses: length = struct.unpack_from("<I", pool, i)[0]; i += 4
        strings.append(data[at:at + length].decode("utf-8", "replace")); at += length
    def column(raw, rows, start, width): return [int.from_bytes(raw[start + width * r: start + width * (r + 1)], "little") for r in range(rows)]
    raw = files["_Columns"]; rows = len(raw) // (2 * size + 4); columns = {}
    parts = [column(raw, rows, 0, size), column(raw, rows, rows * size, 2), column(raw, rows, rows * (size + 2), size), column(raw, rows, rows * (2 * size + 2), 2)]
    for table, number, name, kind in zip(*parts): columns.setdefault(strings[table], []).append((number & 0x7FFF, strings[name], kind))
    for table in wanted:
        if table not in files or table not in columns: print("--", table, "(none)"); continue
        raw, shape = files[table], sorted(columns[table]); widths = [size if k & 0x800 else (2 if (k & 0xFF) <= 2 else 4) for _, _, k in shape]
        rows, start, values = len(raw) // sum(widths), 0, []
        for (_, _, k), w in zip(shape, widths):
            c = column(raw, rows, start, w); start += rows * w
            values.append([strings[v] if k & 0x800 else (v - (1 << (8 * w - 1)) if v else None) for v in c])
        print("--", table, [n for _, n, _ in shape])
        for row in zip(*values): print("  ", *row, sep=" | ")

if __name__ == "__main__": tables(sys.argv[1], sys.argv[2:])
