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

def collect():
    for line in (here / "list.txt").read_text().splitlines():
        if line.startswith("#"): continue
        name = line.split(" | ")[2]; s = slug(name)
        info, route = (json.loads(p.read_text()) if (p := base / "apps" / s / f).exists() else {} for f in ("info.json", "route.json"))
        row = results.setdefault(s, {"name": name})
        row.update({k: info[k] for k in ("version", "kind", "error") if info.get(k)})
        if route:
            row["route"], row["setup"] = route["route"], route["setup"]
            # Those of the console are opened with something to answer, and then end.
            row["answers"] = any(order.startswith("open ") and " | " in order for order in route["orders"])
        if seen := read(s): row["seen"] = seen

STATES = {
    "works": ("✅", "Installs and opens", "Se instala y se abre"),
    "opens": ("🟢", "Opens, but its own installer does not work yet", "Se abre, pero su instalador aún no funciona"),
    "partial": ("🟡", "Opens with problems", "Se abre con problemas"),
    "fails": ("🔴", "Does not open yet", "Aún no se abre"),
    "32 bits": ("⬛", "Only for 32 bits, which windrost does not run", "Solo de 32 bits, que windrost no ejecuta"),
    "not tested": ("⚪", "Not tested", "Sin probar"),
}
CODES = {
    "0xc0000409": ("It detects an error of its own and closes", "Detecta un error propio y se cierra"),
    "0x80000003": ("It stops by itself at the start", "Se detiene solo al empezar"),
    "0xc0000005": ("It uses memory that it does not have", "Usa memoria que no tiene"),
    "0xc0000135": ("A DLL is missing", "Falta una DLL"),
    "0xc0000139": ("A function is missing", "Falta una función"),
}
ERRORS = {
    "not in winget": ("Not in the catalog of winget", "No está en el catálogo de winget"),
    "sha": ("What is downloaded is no longer what the catalog of winget says", "Lo que se descarga ya no es lo que dice el catálogo de winget"),
}

def state_of(row):
    """The state, and why in both languages."""
    route, seen = row.get("route"), row.get("seen")
    if route == "nothing x64 to run": return "32 bits", "", ""
    if not seen or not route:
        error = row.get("error", "")
        for part, (en, es) in ERRORS.items():
            if part in error.lower(): return "not tested", en, es
        return "not tested", error and "It could not be downloaded", error and "No se pudo descargar"
    code = seen["code"]
    does = bool(seen["windows"]) or code == "0x0" and row.get("answers")
    if does and seen.get("installed"): return "works", "", ""
    small = row.get("setup") == "x86"
    if does:
        if "install_code" not in seen and not small: return "works", "It has no installer", "No tiene instalador"
        return ("opens", "Installer of 32 bits", "Instalador de 32 bits") if small else ("opens", "", "")
    missing = re.search(r"falta (.+?) en (\S+?),|no se encuentra (?:(\S+) en )?([\w.+-]+\.\w+)", seen["reason"] + "\n" + seen.get("install_reason", ""))
    if missing:
        function, library = missing[1] or missing[3], missing[2] or missing[4]
        function = (function or "").replace("el n.º ", "#")
        what = f"`{function}` of `{library}`" if function else f"`{library}`"
        return "fails", f"Missing: {what}", "Falta " + what.replace(" of ", " de ")
    if "install_code" in seen and not seen["installed"] and row.get("route") == "installer":
        if "not finish" in seen["end"] or seen["install_code"] is None: return "fails", "Its installer does not finish", "Su instalador no termina"
        if seen["install_code"] == "0x0": return "fails", "Its installer ends well, but installs nothing", "Su instalador acaba bien, pero no instala nada"
        return "fails", f"Its installer fails ({seen['install_code']})", f"Su instalador falla ({seen['install_code']})"
    if code in CODES: return "fails", *(f"{text} ({code})" for text in CODES[code])
    if code == "0x0": return "fails", "It closes without showing anything", "Se cierra sin mostrar nada"
    if code: return "fails", f"It ends with an error ({code})", f"Termina con un error ({code})"
    return "fails", "It shows no window", "No muestra ninguna ventana"

def write(path, language, rows):
    """The report: how many there are of each state, and the apps one by one."""
    say = lambda en, es: (en, es)[language]
    count = {key: sum(row[0] == key for _, _, row in rows) for key in STATES}
    out = [say("# Popular apps", "# Apps populares"), "",
           say("English · [Español](popular-apps.es.md)", "[English](popular-apps.md) · Español"), ""]
    intro = here / say("intro.md", "intro.es.md")
    if intro.exists(): out += [intro.read_text().rstrip(), ""]
    out += [say("## Summary", "## Resumen"), "", say("| State | Apps |", "| Estado | Apps |"), "|---|---|"]
    out += [f"| {sign} {(en, es)[language]} | {count[key]} |" for key, (sign, en, es) in STATES.items()]
    out += ["", say("## App by app", "## App por app"), "",
            say("In the order of the list, from most to least downloaded.", "En el orden de la lista, de más a menos descargada."), "",
            say("| # | App | | What happens |", "| # | App | | Qué pasa |"), "|---|---|---|---|"]
    for number, name, (key, en, es) in rows:
        text = (en, es)[language] or ("" if key == "works" else STATES[key][1 + language])
        out.append(f"| {number} | {name} | {STATES[key][0]} | {text.replace('|', '/')} |")
    path.write_text("\n".join(out) + "\n")

if __name__ == "__main__":
    collect()
    results_file.write_text(json.dumps(results, indent=1, ensure_ascii=False) + "\n")
    for s, row in results.items():
        if seen := row.get("seen"):
            print(s, row.get("route"), f"setup={row.get('setup')}", f"inst={seen.get('install_code')}/{seen.get('installed')}", f"code={seen['code']} win={[w[1] or w[2] for w in seen['windows']][:3]} open={seen['open']}",
                  seen.get("install_reason", ""), seen["reason"], "" if seen["end"] == "done" else seen["end"], sep=" | ")
    rows = []
    for number, (s, row) in enumerate(results.items(), 1):
        state = state_of(row)
        if note := notes.get(s): state = (note.get("state", state[0]), note["en"], note["es"])
        rows.append((number, row["name"], state))
    write(here.parent / "docs/popular-apps.md", 0, rows)
    write(here.parent / "docs/popular-apps.es.md", 1, rows)
