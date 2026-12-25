"""Testfenster (Daten von designfoto.py) starten, mit echter Maus drüberfahren und Ordner doppelklicken.
Aufruf: python tools/maustest.py <pfad\\flink.exe>  – meldet Abstürze aus absturz.log."""
import os, subprocess, sys, time, ctypes, ctypes.wintypes as wt
u = ctypes.windll.user32
exe = sys.argv[1]
tmp = os.path.join(os.environ["TEMP"], "flink-test", "design")
env = dict(os.environ, APPDATA=os.path.join(tmp, "appdata"), FLINK_REG_BASE=r"Software\Flink-Test\design", RUST_BACKTRACE="1")
logf = os.path.join(tmp, "appdata", "flink", "absturz.log")
if os.path.exists(logf): os.remove(logf)
p = subprocess.Popen([exe, os.path.join(tmp, "Projekte")], env=env)
time.sleep(4)
found = []
CB = ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
def cb(h, l):
    pid = wt.DWORD(); u.GetWindowThreadProcessId(h, ctypes.byref(pid))
    if pid.value == p.pid and u.IsWindowVisible(h): found.append(h)
    return True
u.EnumWindows(CB(cb), 0)
h = found[0]; r = wt.RECT(); u.GetWindowRect(h, ctypes.byref(r))
u.SetForegroundWindow(h)
print("Fenster", r.left, r.top, r.right, r.bottom)
def at(x, y): u.SetCursorPos(r.left + x, r.top + y)
def dbl():
    for _ in range(2):
        u.mouse_event(2, 0, 0, 0, 0); u.mouse_event(4, 0, 0, 0, 0); time.sleep(0.05)
steps = [(300, 135, "hover Bilder"), (300, 135, "doppelklick Bilder")]
at(300, 160); time.sleep(1.5); print("hover Code ->", "läuft" if p.poll() is None else "TOT")
at(300, 135); time.sleep(1.5); print("hover Bilder ->", "läuft" if p.poll() is None else "TOT")
dbl(); time.sleep(3); print("Doppelklick Bilder ->", "läuft" if p.poll() is None else "TOT")
u.mouse_event(0x80 if False else 0, 0, 0, 0, 0)
at(300, 300); time.sleep(1.5); print("hover in Bilder ->", "läuft" if p.poll() is None else "TOT")
if p.poll() is None: p.kill()
print(open(logf, encoding="utf-8", errors="replace").read()[:4000] if os.path.exists(logf) else "kein Absturzprotokoll")
