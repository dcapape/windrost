#!/usr/bin/env python3
"""Leaves what fetch.py has downloaded ready for `cargo xtask survey`: <target/survey>/apps/<slug>/share has the
installer, what came out of unpacking it if it cannot be run, and the orders. Usage: prepare.py <target/survey>
name...  It says the names for xtask."""
import json, os, pathlib, shutil, subprocess, sys
sys.path.insert(0, str(pathlib.Path(__file__).parent))
from fetch import machine, slug

SILENT = {"nullsoft": "/S", "inno": "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP-", "burn": "/quiet /norestart"}
# Those that winget gives for these are not enough to install them without anyone answering.
BETTER = {"cygwin": r"--quiet-mode --no-admin --root C:\cygwin64 --local-package-dir C:\Downloads "
                    "--site https://mirrors.kernel.org/sourceware/cygwin/"}
base = pathlib.Path(sys.argv[1]).resolve()

def link(source, target):
    if not target.exists(): subprocess.run(["cp", "-a", "--reflink=auto", source, target], check=True)

def main_folder(x, program):
    """The folder of what has been unpacked that has the program. Of several, the x64 one closest to the top."""
    found = [p for p in x.rglob("*") if p.name.lower() == program.lower() and p.is_file()
             and (machine(p) == "x64" or p.suffix.lower() in (".bat", ".cmd"))]
    if not found: return None, None
    best = min(found, key=lambda p: (len(p.parts), len(str(p))))
    top = best.parent
    # Programs inside «bin» need what is next to it.
    if top.name.lower() in ("bin", "program", "cmd") and top != x: top = top.parent
    return best, top

def prepare(package, identifier, name, program, arguments=""):
    folder = base / "apps" / slug(name)
    info = json.loads((folder / "info.json").read_text())
    share = folder / "share"
    shutil.rmtree(share, ignore_errors=True); share.mkdir()
    orders, x, kind = [], folder / "x", info.get("kind", "")
    opening = f"open {program}" + (f" | {arguments}" if arguments else "")
    if "file" not in info: return None
    setup, inner = folder / info["file"], kind.split(">")[-1]
    if kind.startswith("zip>") and inner in ("wix", "msi", "exe", "inno", "nullsoft", "burn"):
        wanted = [f.replace("\\", "/") for f in info.get("files") or []]
        setup = next((x / f for f in wanted if (x / f).is_file()), None) or setup
    installs = inner in ("wix", "msi", "exe", "inno", "nullsoft", "burn")
    bits = machine(setup)
    if installs:
        file = "setup" + setup.suffix.lower()
        link(setup, share / file)
        if setup.suffix.lower() == ".msi":
            orders.append(rf"install C:\Windows\System32\msiexec.exe | /i E:\{file} /qn /norestart")
        else:
            s = info.get("switches") or {}
            silent = " ".join(filter(None, [s.get("Silent") or SILENT.get(inner, ""), s.get("Custom")])).replace('"', "'")
            silent = BETTER.get(slug(name), silent)
            if inner == "inno": silent += r" /LOG=C:\survey.log"
            orders.append(rf"install E:\{file} | {silent}")
    route = "installer"
    if not installs or bits == "x86":
        single = folder / info.get("portable", info["file"])
        # Some «portable» ones are an installer of 32 bits that leaves the program in a temporary folder.
        if info.get("portable_kind", kind) in ("portable", "portable>portable") and machine(single) == "x64":
            (share / "app").mkdir(); link(single, share / "app" / program)
            route = "portable"
        else:
            best, top = main_folder(x, program)
            if top is None: route = "nothing x64 to run"
            else:
                link(top, share / "app"); route = "unpacked"
        if route != "nothing x64 to run": orders.append(r"copy E:\app | C:\App")
    orders.append(opening)
    (share / "orders.txt").write_text("\n".join(orders) + "\n")
    (folder / "route.json").write_text(json.dumps({"route": route, "setup": bits, "orders": orders}, indent=1))
    return route, bits

names = [n.lower() for n in sys.argv[2:]]
if not names: sys.exit("say which ones: it deletes what it had prepared")
for line in (pathlib.Path(__file__).parent / "list.txt").read_text().splitlines():
    fields = [f.strip() for f in line.split(" | ", 4)]
    if line.startswith("#") or fields[2].lower() not in names: continue
    if not (base / "apps" / slug(fields[2]) / "info.json").exists(): continue
    print(slug(fields[2]), prepare(*fields), sep="\t")
