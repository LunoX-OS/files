"""Schreibt die Liste der freien Software, die in der exe steckt: Pakete, Rust-Standardbibliothek, Schriften, Vorlagen.

Aufruf im Ordner des Programms: python .github/lizenzliste.py <Paket> <Titel> <Ausgabedatei>
Bauhelfer und Makro-Pakete fehlen mit Absicht, ihr Code landet nicht in der exe.
"""
import collections, html, json, os, re, subprocess, sys
from pathlib import Path

ZIEL = "x86_64-pc-windows-msvc"
NAMEN = re.compile(r"^(un)?(licen[sc]e|copying|notice|copyright)", re.I)
ORDNER = ("licenses", "licences", "license")
# Lizenzen, die zur GPL-3.0 passen. Alles andere bricht ab, bis es jemand angesehen hat
PASST = {"MIT", "MIT-0", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "BSL-1.0", "Unicode-3.0", "Unlicense", "0BSD",
         "CC0-1.0", "CDLA-Permissive-2.0", "OFL-1.1", "Ubuntu-font-1.0"}
VERMERK = """Copyright (C) 2026 Lutrix09

This program is free software: you can redistribute it and/or modify it under the terms of the GNU General Public License
as published by the Free Software Foundation, version 3.

This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty
of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License for more details.

You should have received a copy of the GNU General Public License along with this program. If not, see <https://www.gnu.org/licenses/>.

Additional terms under section 7 of the GNU General Public License: No rights are granted to use the name Lunox or the logos.
Modified versions must use their own name and logo, must be marked as modified, and must name Lutrix09 as the author of the original."""
OHNE = ("tests", "test", "benches", "examples", "sqlcipher", "target")


def lies(p):
    roh = Path(p).read_bytes()
    try:
        t = roh.decode("utf-8-sig")
    except UnicodeDecodeError:
        t = roh.decode("latin-1")
    return t.replace("\r\n", "\n").strip("\n")


def kern(t):
    return " ".join(t.split())


def ist_mit(t):
    return "Permission is hereby granted, free of charge" in kern(t) and "Apache License" not in t


def ist_lizenz(n):
    return NAMEN.match(n) and not n.endswith((".rs", ".py", ".sh"))


def eigene(ordner, extra):
    """Lizenzdateien, die ein Paket selbst mitbringt"""
    raus = []
    for p in sorted(ordner.iterdir()):
        if p.is_file() and ist_lizenz(p.name):
            raus.append(p)
        elif p.is_dir() and p.name.lower() in ORDNER:
            raus += sorted(q for q in p.rglob("*") if q.is_file())
    if extra and (p := (ordner / extra).resolve()).is_file() and p not in [q.resolve() for q in raus]:
        raus.append(p)
    return raus


def fremde(name, ordner):
    """Lizenzen von Fremdcode in Unterordnern eines Pakets"""
    if name == "epaint_default_fonts":
        return sorted((ordner / "fonts").glob("*.txt"))
    raus = []
    for r, ds, fs in os.walk(ordner):
        ds[:] = sorted(d for d in ds if d not in OHNE and d.lower() not in ORDNER)
        if Path(r) != ordner:
            raus += [Path(r) / f for f in sorted(fs) if ist_lizenz(f)]
    return raus


def zerlege(ausdruck):
    """„(MIT OR Apache-2.0) AND ISC“ wird [[MIT, Apache-2.0], [ISC]]"""
    e = (ausdruck or "").replace("/", " OR ")
    return [[x.strip(" ()") for x in re.split(r"\s+OR\s+", a.strip(" ()"))] for a in re.split(r"\s+AND\s+", e)]


def waehle(ausdruck, dateien):
    """Wo MIT zur Wahl steht, reicht der MIT-Text, eine nicht passende Wahl (GPL-2.0) fällt weg. Hinweise (NOTICE) kommen immer mit."""
    teile = zerlege(ausdruck)
    if any("GPL" in x for t in teile for x in t):
        dateien = [d for d in dateien if "GNU GENERAL PUBLIC LICENSE" not in d[1]]
    mit = [d for d in dateien if ist_mit(d[1])]
    if not mit or not any("MIT" in t and len(t) > 1 for t in teile):
        return dateien
    behalten = mit + [d for d in dateien if re.match(r"(?i)notice|copyright", Path(d[0]).name)]
    if len(teile) > 1:
        behalten += [d for d in dateien if not re.search(r"(?i)apache|unlicense|zlib|mit", Path(d[0]).name)]
    return list(dict.fromkeys(behalten))


def standardbibliothek(rust, texte):
    """Angaben aus der Datei, die Rust selbst zu seiner Standardbibliothek mitliefert"""
    roh = (rust / "COPYRIGHT-library.html").read_text("utf-8")
    zeilen = [html.unescape(re.sub(r"<[^>]*>", "", z)).rstrip() for z in re.sub(r"<(style|script).*?</\1>", "", roh, flags=re.S).split("\n")]
    start = max(i for i, z in enumerate(zeilen) if z.strip() == "In-tree files")
    ende = max(i for i, z in enumerate(zeilen) if z.strip() == "Out-of-tree dependencies")
    baum = [z.strip() for z in zeilen[start + 1:ende] if z.strip()]
    if not baum or "Rust Project Developers" not in "\n".join(baum):
        raise SystemExit("COPYRIGHT-library.html hat einen neuen Aufbau, bitte lizenzliste.py anpassen")
    pakete = []
    for block in re.split(r"📦\s*", "\n".join(zeilen[ende:]))[1:]:
        name = block.split("\n", 1)[0].strip()
        autoren = (re.search(r"Authors:[ \t]*(.*)", block) or ["", ""])[1].strip()
        lizenz = (re.search(r"License:[ \t]*(.*)", block) or ["", "siehe crates.io"])[1].strip()
        pakete.append(f"{name} | {lizenz} | {autoren or 'keine Angabe'}")
        # Copyright-Zeilen der Pakete, der Wortlaut der Lizenz steht einmal darunter
        for c in dict.fromkeys(z.strip() for z in block.split("\n") if re.match(r"\s*copyright (\(c\)|©|\d{4})", z, re.I)):
            pakete.append("    " + c)
    raus = [*baum, "", "Darin verwendete Pakete, laut Rust für alle Systeme zusammen. Teile für andere Systeme, etwa SGX, Hermit oder WebAssembly, stecken in der Windows-Fassung nicht:", "", *pakete]
    for f in texte:
        raus += ["", "-" * 72, "", lies(rust / "licenses" / f)]
    return raus


def main():
    paket, titel, ausgabe = sys.argv[1], sys.argv[2], Path(sys.argv[3])
    lauf = lambda *a: subprocess.run(a, check=True, capture_output=True, encoding="utf-8").stdout
    m = json.loads(lauf("cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", ZIEL))
    rust = Path(lauf("rustc", "--print", "sysroot").strip()) / "share/doc/rust"
    alle = {p["id"]: p for p in m["packages"]}
    knoten = {n["id"]: n for n in m["resolve"]["nodes"]}
    offen, gesehen = [i for i, p in alle.items() if p["name"] == paket and p["source"] is None], set()
    if len(offen) != 1:
        raise SystemExit(f"Paket {paket} nicht gefunden")
    while offen:
        i = offen.pop()
        if i in gesehen:
            continue
        gesehen.add(i)
        for d in knoten[i]["deps"]:
            makro = any("proc-macro" in t["kind"] for t in alle[d["pkg"]]["targets"])
            if not makro and any(k["kind"] is None for k in d["dep_kinds"]):
                offen.append(d["pkg"])
    pakete = sorted((alle[i] for i in gesehen if alle[i]["source"]), key=lambda p: (p["name"].lower(), p["version"]))

    fremd = [f'{p["name"]} {p["version"]} ({p["license"]})' for p in pakete if not all(PASST & set(t) for t in zerlege(p["license"]))]
    if fremd:
        raise SystemExit("Passt vielleicht nicht zur GPL-3.0, bitte prüfen: " + ", ".join(fremd))

    def wahl(p):  # im Überblick sagen, welche Lizenz gilt, wenn nicht jede passt
        t = zerlege(p["license"])
        return p["license"] + "".join(f" (gewählt: {next(x for x in a if x in PASST)})" for a in t if set(a) - PASST)

    def gleich(p):  # (Lizenzdatei, Lizenz) eines Pakets, das nur eine Lizenz hat
        d = [q for q in eigene(Path(p["manifest_path"]).parent, None) if re.match(r"(?i)licen[sc]e|copying", q.name)]
        return (d[0], p["license"]) if len(d) == 1 else None

    bloecke, fehlt = collections.OrderedDict(), []
    dazu = lambda t, wer: bloecke.setdefault(kern(t), (t, []))[1].append(wer)
    for p in pakete:
        o, wer = Path(p["manifest_path"]).parent, f'{p["name"]} {p["version"]}'
        hole = lambda ps: [(q.relative_to(o).as_posix() if q.is_relative_to(o) else q.name, lies(q)) for q in ps]
        gewaehlt = waehle(p["license"], hole(eigene(o, p.get("license_file"))))
        for rel, t in gewaehlt + hole(fremde(p["name"], o)):
            dazu(t, f"{wer} ({rel})")
        if not [1 for rel, _ in gewaehlt if not re.match(r"(?i)notice|copyright", Path(rel).name)]:
            ids = re.findall(r"[A-Za-z0-9.\-]+", p["license"] or "")
            art = next((a for a in ("MIT", "Apache-2.0", "ISC", "BSD-2-Clause", "Unicode-3.0") if a in ids), None)
            text = lies(rust / "licenses" / f"{art}.txt") if art else next((lies(q[0]) for q in map(gleich, pakete) if q and p["license"] and q[1] == p["license"]), None)
            if not text:
                fehlt.append(f'{wer} ({p["license"]})')
                continue
            dazu(text, f'{wer} (Standardtext {art or p["license"]}, Paket ohne eigene Lizenzdatei. Autoren laut Paket: {", ".join(p["authors"]) or "keine Angabe"})')
    if fehlt:
        raise SystemExit("Kein Lizenztext gefunden für: " + ", ".join(fehlt))

    adresse = os.environ.get("GITHUB_REPOSITORY")
    z = [titel, "", VERMERK, "", *([f"Quelltext: https://github.com/{adresse}", ""] if adresse else []),
         "Der vollständige Text der GPL-3.0 steht ganz unten.", "", "",
         f"{titel} enthält freie Software anderer. Diese Liste nennt Pakete und Lizenzen.", "",
         f"ÜBERSICHT ({len(pakete)} Pakete und die Rust-Standardbibliothek)", "", "Paket | Version | Lizenz | Quelle",
         f'Rust-Standardbibliothek | {lauf("rustc", "-V").split()[1]} | MIT OR Apache-2.0 | https://github.com/rust-lang/rust']
    z += [f'{p["name"]} | {p["version"]} | {wahl(p)} | {p.get("repository") or "https://crates.io/crates/" + p["name"]}' for p in pakete]
    beigaben = sorted(q for q in [*Path(".").glob("**/res/schrift/*LICENSE*"), *Path(".").glob("**/res/lizenzen/*")]
                      if q.is_file() and "target" not in q.parts and "Diese Liste nennt Pakete und Lizenzen" not in lies(q))
    if beigaben:
        z += ["", "", "MITGELIEFERTE SCHRIFTEN UND VORLAGEN"]
        for q in beigaben:
            z += ["", "-" * 72, q.name, "-" * 72, "", lies(q)]
    if any(p["name"] == "libsqlite3-sys" for p in pakete):
        z += ["", "Hinweis: libsqlite3-sys baut SQLite mit ein. SQLite ist gemeinfrei (https://sqlite.org/copyright.html)."]
    z += ["", "", "RUST-STANDARDBIBLIOTHEK", "", *standardbibliothek(rust, ["MIT.txt", "BSD-2-Clause.txt", "Unicode-3.0.txt"])]
    z += ["", "", "LIZENZTEXTE DER PAKETE"]
    for t, wer in bloecke.values():
        z += ["", "=" * 72, *dict.fromkeys(wer), "=" * 72, "", t]
    # Bindet das Programm LICENSE schon selbst ein, reicht das
    if not any(re.search(r'include_str!\("[./]*LICENSE"\)', lies(q)) for q in Path(".").glob("**/*.rs") if "target" not in q.parts):
        z += ["", "=" * 72, f"{titel} (GPL-3.0-only)", "=" * 72, "", lies("LICENSE")]
    ausgabe.parent.mkdir(parents=True, exist_ok=True)
    ausgabe.write_text("\n".join(z) + "\n", "utf-8", newline="\n")
    print(f"{ausgabe}: {len(pakete)} Pakete, {len(bloecke)} Texte, {ausgabe.stat().st_size // 1024} KB")


main()
