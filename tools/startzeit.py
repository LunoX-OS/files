"""Paket 8: misst Kaltstart, Wiederöffnen aus dem Infobereich und Speicher im Leerlauf.

Aufruf:  python tools/startzeit.py <pfad\\flink.exe> [läufe] [--flink]
(--flink misst das bisherige Programm mit seinem alten Namen)

Nutzt einen eigenen Einstellungsordner unter %TEMP%\\flink-test\\appdata-mess, stört also eine
laufende echte Flink-Instanz nicht (die Einzelinstanz-Sperre hängt am Einstellungsordner).
- Kaltstart: Prozess starten bis sein Hauptfenster sichtbar ist (erstes Bild gemalt).
- Aus dem Infobereich: Fenster per Schließen verstecken, zweiten Start auslösen, bis das Fenster der
  ersten Instanz wieder sichtbar ist (inklusive Start des zweiten Prozesses).
- Speicher 10 s nach dem Start: privater Arbeitssatz (der Wert im Task-Manager), dazu Arbeitsspeicher
  gesamt und zugesagter privater Speicher.
"""

import ctypes
import ctypes.wintypes as wt
import json
import os
import statistics
import subprocess
import sys
import time

ALT = "--flink" in sys.argv
if ALT:
    sys.argv.remove("--flink")
DATA, ID = ("flink", "Flink") if ALT else ("lunox-files", "LunoxFiles")

user32 = ctypes.WinDLL("user32", use_last_error=True)
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
psapi = ctypes.WinDLL("psapi", use_last_error=True)

EnumWindowsProc = ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
user32.EnumWindows.argtypes = [EnumWindowsProc, wt.LPARAM]
user32.GetWindowThreadProcessId.argtypes = [wt.HWND, ctypes.POINTER(wt.DWORD)]
user32.IsWindowVisible.argtypes = [wt.HWND]
user32.GetWindowTextLengthW.argtypes = [wt.HWND]
user32.FindWindowW.argtypes = [wt.LPCWSTR, wt.LPCWSTR]
user32.FindWindowW.restype = wt.HWND
user32.PostMessageW.argtypes = [wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM]
user32.SendMessageW.argtypes = [wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM]
user32.SendMessageW.restype = ctypes.c_ssize_t

WM_CLOSE = 0x0010
WM_COPYDATA = 0x004A


class COPYDATASTRUCT(ctypes.Structure):
    _fields_ = [("dwData", ctypes.c_size_t), ("cbData", wt.DWORD), ("lpData", ctypes.c_void_p)]


class PMC(ctypes.Structure):
    _fields_ = [
        ("cb", wt.DWORD), ("PageFaultCount", wt.DWORD), ("PeakWorkingSetSize", ctypes.c_size_t),
        ("WorkingSetSize", ctypes.c_size_t), ("QuotaPeakPagedPoolUsage", ctypes.c_size_t),
        ("QuotaPagedPoolUsage", ctypes.c_size_t), ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t),
        ("QuotaNonPagedPoolUsage", ctypes.c_size_t), ("PagefileUsage", ctypes.c_size_t),
        ("PeakPagefileUsage", ctypes.c_size_t), ("PrivateUsage", ctypes.c_size_t),
        ("PrivateWorkingSetSize", ctypes.c_size_t), ("SharedCommitUsage", ctypes.c_ulonglong),
    ]


def main_window(pid):
    """Sichtbares Fenster mit Titel dieses Prozesses (das unsichtbare Auftragsfenster zählt nicht)."""
    found = []

    def cb(h, _):
        p = wt.DWORD()
        user32.GetWindowThreadProcessId(h, ctypes.byref(p))
        if p.value == pid and user32.IsWindowVisible(h) and user32.GetWindowTextLengthW(h) > 0:
            found.append(h)
        return True

    user32.EnumWindows(EnumWindowsProc(cb), 0)
    return found[0] if found else None


def wait_visible(pid, timeout=10.0):
    t = time.perf_counter()
    while time.perf_counter() - t < timeout:
        if main_window(pid):
            return True
        time.sleep(0.001)
    return False


def instance_class(appdata):
    h = 0xCBF29CE484222325
    for b in appdata.lower().encode("utf-8"):
        h ^= b
        h = (h * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return f"{ID}Ipc-{h:016x}"


def send(appdata, text):
    hwnd = user32.FindWindowW(instance_class(appdata), None)
    if not hwnd:
        return False
    data = ctypes.create_unicode_buffer(text)
    cds = COPYDATASTRUCT(0x464C, len(text) * 2, ctypes.cast(data, ctypes.c_void_p))
    return user32.SendMessageW(hwnd, WM_COPYDATA, 0, ctypes.addressof(cds)) == 1


def memory(pid):
    h = kernel32.OpenProcess(0x1000 | 0x0010, False, pid)  # QUERY_LIMITED_INFORMATION | VM_READ
    pmc = PMC()
    pmc.cb = ctypes.sizeof(PMC)
    psapi.GetProcessMemoryInfo(h, ctypes.byref(pmc), pmc.cb)
    kernel32.CloseHandle(h)
    return pmc.PrivateUsage / 2**20, pmc.WorkingSetSize / 2**20, pmc.PrivateWorkingSetSize / 2**20


def prepare_appdata():
    tmp = os.environ["TEMP"]
    appdata = os.path.join(tmp, "flink-test", "appdata-mess")
    folder = os.path.join(tmp, "flink-test", "mess-ordner")
    os.makedirs(os.path.join(appdata, DATA), exist_ok=True)
    os.makedirs(folder, exist_ok=True)
    for i in range(200):
        p = os.path.join(folder, f"datei {i:03}.txt")
        if not os.path.exists(p):
            open(p, "w").close()
    s = {"panes": [[{"path": folder, "sort_key": 0, "descending": False}]], "window_pos": [1100, 320], "tray": True, "look": 0 if ALT else 4}
    with open(os.path.join(appdata, DATA, "settings.json"), "w", encoding="utf-8") as f:
        json.dump(s, f)
    return appdata


def main():
    exe = sys.argv[1]
    runs = int(sys.argv[2]) if len(sys.argv) > 2 else 7
    appdata = prepare_appdata()
    env = dict(os.environ, APPDATA=appdata)
    send(appdata, "quit")
    time.sleep(0.5)
    cold, tray, mem = [], [], None
    for r in range(runs):
        t0 = time.perf_counter()
        p = subprocess.Popen([exe], env=env)
        if not wait_visible(p.pid):
            print("Fenster erschien nicht")
            p.kill()
            return
        cold.append((time.perf_counter() - t0) * 1000)
        if r == 0:
            time.sleep(10)
            mem = memory(p.pid)
        # Schließen = im Infobereich verstecken
        time.sleep(0.5)
        user32.PostMessageW(main_window(p.pid), WM_CLOSE, 0, 0)
        t = time.perf_counter()
        while main_window(p.pid) and time.perf_counter() - t < 3:
            time.sleep(0.01)
        if main_window(p.pid) or p.poll() is not None:
            print("Verstecken hat nicht geklappt")
            p.kill()
            return
        time.sleep(0.5)
        for _ in range(3):
            t0 = time.perf_counter()
            q = subprocess.Popen([exe], env=env)
            if not wait_visible(p.pid, 5):
                print("Wiederöffnen hat nicht geklappt")
                p.kill()
                q.kill()
                return
            tray.append((time.perf_counter() - t0) * 1000)
            q.wait(5)
            time.sleep(0.3)
            user32.PostMessageW(main_window(p.pid), WM_CLOSE, 0, 0)
            time.sleep(0.4)
        send(appdata, "quit")
        try:
            p.wait(6)
        except subprocess.TimeoutExpired:
            print("Beenden hat nicht geklappt")
            p.kill()
            return
        time.sleep(0.5)
    print(f"Kaltstart bis Fenster sichtbar: Median {statistics.median(cold):.0f} ms (min {min(cold):.0f}, max {max(cold):.0f}, {len(cold)} Läufe)")
    print(f"Aus dem Infobereich wieder sichtbar: Median {statistics.median(tray):.0f} ms (min {min(tray):.0f}, max {max(tray):.0f}, {len(tray)} Läufe)")
    print(f"Speicher 10 s nach Start: Task-Manager-Wert (privater Arbeitssatz) {mem[2]:.0f} MB, "
          f"Arbeitsspeicher gesamt {mem[1]:.0f} MB, zugesagt privat {mem[0]:.0f} MB")


if __name__ == "__main__":
    main()
