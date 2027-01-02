#!/usr/bin/env python3
"""Writes docs/popular-apps.md and docs/popular-apps.es.md from what the machines left. Usage: report.py <target/survey>
What a person has seen in the pictures is in notes.json, and counts more than what is deduced from the log."""
import json, pathlib, re, sys

here = pathlib.Path(__file__).resolve().parent
base = pathlib.Path(sys.argv[1]).resolve()
sys.path.insert(0, str(here))
from fetch import slug

results_file, notes_file = here / "results.json", here / "notes.json"
notes = json.loads(notes_file.read_text()) if notes_file.exists() else {}
results = json.loads(results_file.read_text()) if results_file.exists() else {}

def reason(text):
    """The line that best explains a failure, as windrost says it."""
    for pattern in (r"falta ([^\n]+?), que windrost aún no tiene", r"no se encuentra ([^\n]+)", r"does not open: ([^\n]+)",
                    r"does not start: ([^\n]+)", r"not found: ([^\n]+)"):
        if found := re.search(pattern, text): return found[0].strip()[:160]
    return ""

def read(name):
    """What the log of an app says, or None if it has not been tried."""
    folder = base / "logs" / name
    if not (folder / "end.txt").exists(): return None
    log = (folder / "log.txt").read_text("utf-8", "replace") if (folder / "log.txt").exists() else ""
    end = (folder / "end.txt").read_text().strip()
    if "not installed: its disk" in end or "does not boot" in end or "[survey]" not in log: return None
    installing, _, opening = log.partition("[survey] order open")
    r = {"end": end}
    if "order install" in installing:
        code = re.search(r"installer ended with (0x[0-9a-f]+)", installing)
        count = re.search(r"programs installed: (\d+)", installing)
        r["install_code"] = code[1] if code else None
        r["installed"] = int(count[1]) if count else 0
        r["install_reason"] = reason(installing)
    code = re.search(r"program ended with (0x[0-9a-f]+)", opening)
    result = re.search(r"result: (\d+) windows, (\d+) programs", opening)
    r["code"] = code[1] if code else None
    r["windows"] = re.findall(r"window (\d+x\d+) «(.*?)» class «(.*?)» of (.*)", opening)
    r["open"] = int(result[2]) if result else 0
    r["reason"] = reason(opening)
    r["finished"] = bool(result)
    return r

if __name__ == "__main__":
    for line in (here / "list.txt").read_text().splitlines():
        if line.startswith("#"): continue
        name = line.split(" | ")[2]; s = slug(name)
        info, route = (json.loads(p.read_text()) if (p := base / "apps" / s / f).exists() else {} for f in ("info.json", "route.json"))
        row = results.setdefault(s, {"name": name})
        row.update({k: info[k] for k in ("version", "kind", "error") if info.get(k)})
        if route: row["route"], row["setup"] = route["route"], route["setup"]
        if seen := read(s): row["seen"] = seen
    results_file.write_text(json.dumps(results, indent=1, ensure_ascii=False) + "\n")
    for s, row in results.items():
        if seen := row.get("seen"):
            print(s, row.get("route"), f"setup={row.get('setup')}", f"inst={seen.get('install_code')}/{seen.get('installed')}", f"code={seen['code']} win={[w[1] or w[2] for w in seen['windows']][:3]} open={seen['open']}",
                  seen.get("install_reason", ""), seen["reason"], "" if seen["end"] == "done" else seen["end"], sep=" | ")
