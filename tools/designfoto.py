"""Bildschirmfoto von Flink für Design-Arbeit (nur Testordner, eigene Einstellungen).

Aufruf: python -I tools/designfoto.py <ausgabe.png> [--hell] [--vorschau] [--kacheln] [--zwei] [--debug] [--farben] [--fenster=1320x820] [--gemeinsam=JSON] [--eingabe=…]
Startet target/<debug|release>/flink.exe mit APPDATA in %TEMP%\\flink-test\\design\\appdata.
"""
import json, os, subprocess, sys, time
from pathlib import Path

root = Path(__file__).resolve().parent.parent
out = Path(sys.argv[1]).resolve()
flags = set(sys.argv[2:])
tmp = Path(os.environ["TEMP"]) / "flink-test" / "design"
data = tmp / "Projekte"
appdata = tmp / "appdata"

# Testordner mit typischen Dateien
for d in ["Bilder", "Dokumente", "Musik", "Spiele", "Code", "Downloads"]:
    (data / d).mkdir(parents=True, exist_ok=True)
files = {
    "Bewerbung Anschreiben.docx": 48_210, "Lebenslauf 2027.pdf": 912_400, "Notizen.txt": 2_310,
    "main.rs": 18_400, "Cargo.toml": 820, "Präsentation Server.pptx": 5_612_000,
    "Budget Dezember.xlsx": 31_900, "setup.exe": 74_000_000, "Archiv Fotos.zip": 412_000_000,
    "README.md": 4_100, "Video Silvester.mp4": 820_000_000, "Song.mp3": 6_200_000,
}
for name, size in files.items():
    p = data / name
    if not p.exists() or p.stat().st_size != size:
        with open(p, "wb") as f:
            f.truncate(size)
for rel, size in {"Spiele/Spielstand.pak": 640_000_000, "Spiele/Mods/mod.jar": 12_000_000, "Downloads/Treiber.exe": 156_000_000,
                  "Code/flink/target.bin": 88_000_000, "Dokumente/Scan.pdf": 3_400_000}.items():
    p = data / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    if not p.exists() or p.stat().st_size != size:
        with open(p, "wb") as f:
            f.truncate(size)
(data / "Notizen.txt").write_text("Flink Testdatei\nZweite Zeile\n", encoding="utf-8")
from PIL import Image as _I, ImageDraw as _D
for i, (a, b) in enumerate([((255,140,40),(120,40,160)), ((30,120,220),(20,200,160)), ((240,70,90),(250,200,80)), ((60,60,70),(200,210,230)), ((20,160,90),(230,240,120)), ((90,40,200),(20,180,240))]):
    f = data / "Bilder" / f"Foto {i+1:02}.png"
    if not f.exists():
        im = _I.new("RGB", (640, 420)); d = _D.Draw(im)
        for y in range(420):
            t = y / 419; d.line([(0, y), (640, y)], fill=tuple(int(a[k]*(1-t)+b[k]*t) for k in range(3)))
        d.ellipse([380, 60, 560, 240], fill=(255, 245, 220)); im.save(f)
(data / "main.rs").write_text('fn main() {\n    let flink = "schnell";\n    println!("{flink}");\n}\n', encoding="utf-8")

cfg_dir = appdata / "lunox-files"
cfg_dir.mkdir(parents=True, exist_ok=True)
groesse = next((a[10:] for a in flags if a.startswith("--fenster=")), "1320x820")
view = "TilesLarge" if "--kacheln" in flags else "Details"
path = str(data)
settings = {
    "window_size": [float(v) / 0.9 for v in groesse.split("x")], "window_pos": [60, 60],
    "panes": [[{"path": path, "sort_key": 0, "descending": False},
               {"path": str(data / "Code"), "sort_key": 0, "descending": False}]]
             + ([[{"path": str(data / "Bilder"), "sort_key": 0, "descending": False}]] if "--zwei" in flags else []),
    "active_tabs": [0, 0], "split": "--zwei" in flags, "view": view,
    "look": 4, "accent": 4, "pins": [path, str(data / "Code")], "light": "--hell" in flags,
    "preview": "--vorschau" in flags, "compact": "--kompakt" in flags, "tray": False, "win_e": False, "file_dialogs": False,
}
(cfg_dir / "settings.json").write_text(json.dumps(settings), encoding="utf-8")
(cfg_dir / "favoriten.json").unlink(missing_ok=True)
farben = {str(data / "Code").lower(): 5, str(data / "Musik").lower(): 3} if "--farben" in flags else {}
(cfg_dir / "ordnerfarben.json").write_text(json.dumps(farben), encoding="utf-8")
# Gemeinsamer Look: --gemeinsam='{"hell":true,"farbton":240}'
gem = appdata / "Lunox" / "gemeinsam.json"
gem.unlink(missing_ok=True)
for a in sys.argv[2:]:
    if a.startswith("--gemeinsam="):
        gem.parent.mkdir(exist_ok=True)
        gem.write_text(json.dumps({"fassung": 1, "aussehen": json.loads(a.split("=", 1)[1]), "apps": {}}), encoding="utf-8")

exe = Path(os.environ.get("CARGO_TARGET_DIR", root / "target")) / ("debug" if "--debug" in flags else "release") / "flink.exe"
env = dict(os.environ, APPDATA=str(appdata), FLINK_SHOT=str(out.with_suffix(".bmp")),
           FLINK_REG_BASE=r"Software\Flink-Test\design")
pal = [a for a in sys.argv[2:] if a.startswith("--befehl=")]
if pal:
    env["FLINK_SHOT_PALETTE"] = pal[0].split("=", 1)[1]
if "--git" in flags and not (data / ".git").exists():
    g = lambda *a: subprocess.run(["git", "-C", str(data), *a], capture_output=True)
    g("init", "-q"); g("add", "main.rs", "Cargo.toml", "README.md", "Code")
    g("-c", "user.name=Test", "-c", "user.email=test@localhost", "commit", "-qm", "start")
    (data / "README.md").write_text("# Geaendert\n", encoding="utf-8")
    (data / "Code" / "neu.rs").write_text("// neu\n", encoding="utf-8")
sel = [a for a in sys.argv[2:] if a.startswith("--auswahl=")]
env["FLINK_SHOT_SELECT"] = sel[0].split("=", 1)[1] if sel else ""
ein = [a for a in sys.argv[2:] if a.startswith("--eingabe=")]
if ein:
    env["FLINK_SHOT_EINGABE"] = ein[0].split("=", 1)[1]
if "FLINK_SHOT_MS" not in env and ein:
    env["FLINK_SHOT_MS"] = "3500"
t = time.time()
start_dir = str(data / "Bilder") if "--kacheln" in flags else path
subprocess.run([str(exe), start_dir], env=env, timeout=60)
from PIL import Image
Image.open(out.with_suffix(".bmp")).save(out)
out.with_suffix(".bmp").unlink()
print(f"{out} ({time.time() - t:.1f}s)")
