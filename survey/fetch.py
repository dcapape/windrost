#!/usr/bin/env python3
"""Downloads the installers of the apps of installers.json, checks them and unpacks them, without running
anything. Usage: fetch.py <target/survey> [name]...  It writes <target/survey>/apps/<slug>/info.json"""
import concurrent.futures as cf, hashlib, json, os, pathlib, re, shutil, struct, subprocess, sys

ORDER = ["wix", "msi", "burn", "inno", "nullsoft", "exe", "zip>wix", "zip>exe", "zip>inno", "zip>portable",
         "portable", "portable>portable", "zip", "msix", "appx"]
AGENT = "Mozilla/5.0 (Windows NT 10.0; Win64; x64)"
base = pathlib.Path(sys.argv[1]).resolve()

def slug(name): return re.sub(r"[^a-z0-9]+", "-", name.lower()).strip("-")

def kind(i): return i["type"] + (">" + i["nested"] if i.get("nested") else "")

def choose(installers, kinds=ORDER):
    def score(i):
        arch = {"x64": 0, "neutral": 1, "x86": 2}.get(i["arch"], 9)
        locale = {None: 0, "en-US": 0, "es-ES": 1}.get(i.get("locale"), 2)
        return arch, kinds.index(kind(i)) if kind(i) in kinds else 99, locale, i.get("scope") != "machine"
    usable = [i for i in installers if score(i)[0] < 9 and score(i)[1] < 99]
    return min(usable, key=score) if usable else None

def machine(path):
    """x64, x86, arm64, or None if it is not a program."""
    try:
        with open(path, "rb") as f:
            head = f.read(4096)
            if head[:2] != b"MZ": return None
            at = struct.unpack_from("<I", head, 60)[0]
            f.seek(at); nt = f.read(6)
            if nt[:4] != b"PE\0\0": return None
            return {0x8664: "x64", 0x14c: "x86", 0xaa64: "arm64"}.get(struct.unpack_from("<H", nt, 4)[0], "other")
    except (OSError, struct.error): return None

def download(i, folder):
    name = re.sub(r"[^\w.+-]", "_", i["url"].split("?")[0].rstrip("/").rsplit("/", 1)[-1]) or "setup"
    kinds = {"wix": ".msi", "msi": ".msi", "zip": ".zip", "msix": ".msix", "appx": ".appx"}
    end = kinds.get(i["type"], ".exe")
    if not name.lower().endswith((".exe", ".msi", ".zip", ".msix", ".appx", ".msixbundle", ".appxbundle")): name += end
    path = folder / name
    if not path.exists():
        part = folder / (name + ".part")
        r = subprocess.run(["curl", "-fsSL", "-A", AGENT, "--retry", "2", "-m", "900", "-o", part, i["url"]],
                           capture_output=True, text=True)
        if r.returncode: part.unlink(missing_ok=True); raise RuntimeError("download: " + r.stderr.strip()[-150:])
        with open(part, "rb") as f: sha = hashlib.file_digest(f, "sha256").hexdigest() if hasattr(hashlib, "file_digest") \
            else hash_file(f)
        if i["sha"] and sha.lower() != i["sha"].lower(): part.unlink(); raise RuntimeError("the SHA-256 is not that of winget")
        part.rename(path)
    return path

def hash_file(f):
    h = hashlib.sha256()
    while block := f.read(1 << 20): h.update(block)
    return h.hexdigest()

def unpack(path, folder):
    """7-Zip opens zip, msi, msix, NSIS, burn and many others. What it unpacks is not run."""
    if folder.exists(): return
    folder.mkdir()
    subprocess.run(["7z", "x", "-y", "-bd", "-p-", f"-o{folder}", str(path)], capture_output=True, timeout=600)
    for inner in list(folder.rglob("*")):  # Squirrel, electron-builder and packages inside
        if inner.suffix.lower() in (".nupkg", ".7z", ".cab", ".msix", ".appx") and "arm64" not in inner.name.lower() and "_x86" not in inner.name.lower() and inner.is_file() and inner.stat().st_size > 1 << 20:
            out = inner.with_name(inner.name + ".d"); out.mkdir()
            subprocess.run(["7z", "x", "-y", "-bd", "-p-", f"-o{out}", str(inner)], capture_output=True, timeout=600)

def one(app):
    folder = base / "apps" / slug(app["name"]); folder.mkdir(parents=True, exist_ok=True)
    info = {"name": app["name"], "id": app["id"], "version": app.get("version")}
    try:
        i = choose(app["installers"])
        if not i: raise RuntimeError(app.get("error") or "no installer for x64 or x86")
        path = download(i, folder)
        info |= {"file": path.name, "kind": kind(i), "declared": i["arch"], "machine": machine(path), "size": path.stat().st_size,
                 "switches": i.get("switches"), "files": i.get("files"), "scope": i.get("scope"), "depends": i.get("dependencies")}
        portable = ["portable", "portable>portable", "zip>portable", "zip", "msix", "appx"]
        other = choose([i for i in app["installers"] if i["arch"] == "x64"], portable)
        if info["machine"] == "x86" and other:
            # The installer cannot be run, but its author also has the app without one.
            second = download(other, folder)
            info |= {"portable": second.name, "portable_kind": kind(other)}
        unpack(folder / info.get("portable", path.name), folder / "x")
        found = {}
        for p in (folder / "x").rglob("*"):
            if p.is_file() and not p.is_symlink() and (m := machine(p)): found.setdefault(m, []).append(str(p.relative_to(folder / "x")))
        info["programs"] = {m: len(v) for m, v in found.items()}
    except Exception as e: info["error"] = str(e)[:300]
    (folder / "info.json").write_text(json.dumps(info, indent=1))
    print(info["name"], info.get("kind"), f"stub={info.get('machine')}", f"{info.get('size', 0) >> 20}M", info.get("programs"), info.get("error", ""), sep=" | ", flush=True)

if __name__ == "__main__":
    apps = json.loads((base / "installers.json").read_text())
    names = [n.lower() for n in sys.argv[2:]]
    apps = [a for a in apps if not names or a["name"].lower() in names]
    with cf.ThreadPoolExecutor(4) as pool: list(pool.map(one, apps))
