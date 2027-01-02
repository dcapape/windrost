#!/usr/bin/env python3
"""Turns list.txt into installers.json: for each app, its latest version and its installers, with their
address, SHA-256, architecture and kind, from the index of winget. Usage: resolve.py <index.db> <out.json>"""
import concurrent.futures as cf, json, re, sqlite3, subprocess, sys, pathlib, yaml

HERE = pathlib.Path(__file__).parent
db = sqlite3.connect(sys.argv[1])
db.create_function("low", 1, str.lower)

def get(url, *extra):
    return subprocess.run(["curl", "-sSL", "-m", "40", "--retry", "2", *extra, url],
                          capture_output=True).stdout

def version_key(text):
    return [(1, int(p), "") if p.isdigit() else (0, 0, p) for p in re.split(r"[.\-+_ ]", text)]

def manifest_path(identifier):
    rows = db.execute("select v.version, m.pathpart from manifest m join ids i on i.rowid=m.id "
                      "join versions v on v.rowid=m.version where low(i.id)=?", (identifier.lower(),)).fetchall()
    if not rows: return None
    version, part = max(rows, key=lambda r: version_key(r[0]))
    parts = []
    while part is not None:
        part, name = db.execute("select parent, pathpart from pathparts where rowid=?", (part,)).fetchone()
        parts.insert(0, name)
    return version, "/".join(parts)

# Not in winget: taken from where their authors publish them.
def github(repo, pattern):
    data = json.loads(get(f"https://api.github.com/repos/{repo}/releases/latest"))
    asset = next(a for a in data["assets"] if re.search(pattern, a["name"]))
    digest = (asset.get("digest") or "").removeprefix("sha256:")
    return data["tag_name"], asset["browser_download_url"], digest
def gradle():
    d = json.loads(get("https://services.gradle.org/versions/current"))
    return d["version"], d["downloadUrl"], d["checksum"]
def maven():
    page = get("https://dlcdn.apache.org/maven/maven-3/").decode()
    v = max(re.findall(r'href="(3\.[\d.]+)/"', page), key=version_key)
    return v, f"https://dlcdn.apache.org/maven/maven-3/{v}/binaries/apache-maven-{v}-bin.zip", ""
MANUAL = {
    "ArtifexSoftware.GhostScript": lambda: github("ArtifexSoftware/ghostpdl-downloads", r"^gs\d+w64\.exe$"),
    "cmderdev.cmder": lambda: github("cmderdev/cmder", r"^cmder_mini\.zip$"),
    "Gradle.Gradle": gradle, "Apache.Maven": maven,
}

# The same apps without an installer, from their authors, for those whose installer is of 32 bits.
PORTABLE = {
    "Microsoft.VisualStudioCode": "https://update.code.visualstudio.com/latest/win32-x64-archive/stable",
}

def resolve(entry, where):
    package, identifier, name = entry
    app = {"package": package, "id": identifier, "name": name, "installers": []}
    try:
        if identifier in MANUAL:
            version, url, sha = MANUAL[identifier]()
            app["version"] = version
            app["installers"] = [{"arch": "x64", "type": "zip" if url.endswith("zip") else "exe", "url": url, "sha": sha}]
        elif where:
            app["version"], path = where
            m = yaml.safe_load(get("https://cdn.winget.microsoft.com/cache/" + path))
            for i in m["Installers"]:
                field = lambda k: i.get(k, m.get(k))
                app["installers"].append({
                    "arch": i.get("Architecture"), "type": field("InstallerType"), "nested": field("NestedInstallerType"),
                    "files": [f.get("RelativeFilePath") for f in field("NestedInstallerFiles") or []],
                    "scope": field("Scope"), "locale": field("InstallerLocale"), "switches": field("InstallerSwitches"),
                    "dependencies": [d["PackageIdentifier"] for d in (field("Dependencies") or {}).get("PackageDependencies", [])],
                    "url": i["InstallerUrl"], "sha": i.get("InstallerSha256", "")})
        else: app["error"] = "not in winget"
        if identifier in PORTABLE:
            app["installers"].append({"arch": "x64", "type": "zip", "url": PORTABLE[identifier], "sha": ""})
    except Exception as e: app["error"] = repr(e)
    for i in app["installers"][:8]:
        head = get(i["url"], "-I", "-A", "Mozilla/5.0").decode("latin1").lower()
        sizes = re.findall(r"content-length: *(\d+)", head)
        i["size"] = int(sizes[-1]) if sizes else 0
    return app

lines = [[f.strip() for f in l.split("|")] for l in (HERE / "list.txt").read_text().splitlines() if l and l[0] != "#"]
where = [manifest_path(l[1]) for l in lines]
with cf.ThreadPoolExecutor(24) as pool: apps = list(pool.map(resolve, lines, where))
pathlib.Path(sys.argv[2]).write_text(json.dumps(apps, indent=1))
for a in apps:
    print(a["name"], a.get("version"), a.get("error", ""), *sorted({f"{i['arch']}/{i['type']}{'>'+i['nested'] if i.get('nested') else ''}:{i.get('size',0)>>20}M" for i in a["installers"]}), sep=" | ")
