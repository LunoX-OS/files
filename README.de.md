<p align="center"><img src=".github/bilder/kopf-de.webp" width="100%" alt="Lunox Files. Dateien und Ordner, mit Suche über alle festen Laufwerke."></p>

<p align="center"><a href="README.md">English</a> &nbsp;·&nbsp; <b>Deutsch</b></p>

Dateien finden, während du tippst, und direkt in der Liste sehen, was deinen Speicher frisst. Gehört zur [Lunox-Familie](https://github.com/LunoX-OS), läuft aber auch allein.

<p><a href="https://github.com/LunoX-OS/files/releases/latest/download/Lunox-Files-Setup.exe"><img src=".github/bilder/laden-de.webp" height="44" alt="Lunox Files herunterladen"></a></p>

**Verfügbar für Windows 11 mit 64 Bit.** Windows 10 ist nicht getestet. Kostenlos, ohne Konto, ohne Werbung.

## Was drinsteckt

- **Suche über alle festen Laufwerke**, während du tippst.
- **Ordnergrößen** direkt in der Liste.
- **Tabs und Vorschau:** mehrere Ordner in einem Fenster, der Inhalt daneben.
- **Ersetzt den Explorer**, wenn du das willst. Ein Schalter macht es an, derselbe Schalter holt den Explorer zurück.
- **Dein Aussehen:** Farbe, Größe und Stil übernimmt Files aus [Lunox Deck](https://github.com/LunoX-OS/deck), falls du es benutzt.

Gut zu wissen, wenn Files den Explorer ersetzt: Verschwindet die Programmdatei, etwa weil ein Virenscanner sie löscht, öffnen sich Ordner erst wieder, wenn du Files neu installierst oder in Windows unter „Installierte Apps“ entfernst.

## Was ins Netz geht

Nur eins: Files fragt höchstens einmal am Tag bei GitHub nach, ob es eine neue Version gibt. GitHub sieht dabei deine IP-Adresse und den Namen des Programms. Geladen oder gestartet wird dabei nichts. Die Nachfrage kannst du in den Einstellungen abschalten. Damit die Suche schnell ist, merkt sich Files die Dateinamen deiner festen Laufwerke in einer Liste. Sie bleibt auf deinem PC.

## Sag mir, wie du es findest

Lunox Files ist ganz neu. Schreib mir, wie du es findest, auch wenn dich etwas nervt. Ein Satz reicht.

**[Meinung schreiben](https://github.com/LunoX-OS/files/issues/new?template=1-review.yml)** &nbsp;·&nbsp; **[Fehler melden](https://github.com/LunoX-OS/files/issues/new?template=2-bug.yml)** &nbsp;·&nbsp; **[Idee vorschlagen](https://github.com/LunoX-OS/files/issues/new?template=3-idea.yml)**

Du brauchst dafür ein kostenloses GitHub-Konto, und was du dort schreibst, ist öffentlich. Kein Konto? Schreib einen Kommentar auf [TikTok](https://www.tiktok.com/@lunox_os).

## Download prüfen

Lunox Files ist nicht signiert, denn ein Zertifikat kostet jedes Jahr Geld. Windows sagt deshalb wahrscheinlich „Unbekannter Herausgeber“ oder „Der Computer wurde durch Windows geschützt“. Bevor du auf **Weitere Informationen** und **Trotzdem ausführen** klickst, öffne PowerShell im Download-Ordner:

```powershell
Get-FileHash Lunox-Files-Setup.exe
```

Das Ergebnis muss mit der Zahl in `SHA256SUMS.txt` auf der [Release-Seite](https://github.com/LunoX-OS/files/releases/latest) übereinstimmen. Mit der [GitHub CLI](https://cli.github.com) prüfst du auch, dass GitHub die Datei aus diesem Quelltext gebaut hat:

```powershell
gh attestation verify Lunox-Files-Setup.exe --repo LunoX-OS/files
```

Schlägt dein Virenschutz an, schalte ihn nicht ab. Prüf die Zahl und [schreib mir, was gemeldet wurde](https://github.com/LunoX-OS/files/issues/new?template=2-bug.yml). Wenn du unsicher bist, starte die Datei nicht.

## Aktualisieren und entfernen

Beende Lunox Files ganz, auch neben der Uhr, falls dort ein Symbol ist. Dann lade das neue Setup und starte es, deine Einstellungen bleiben.

Nach einem Update kann deine Firewall noch einmal nach Lunox Files fragen und das Programm so lange blockieren, weil sich die Datei geändert hat. Beim Testen von Lunox Deck hat die Firewall von Avira das getan. Prüf erst die Zahl vom neuen Setup, wie oben beschrieben, und entscheide dann selbst.

Los wirst du Lunox Files in Windows unter „Installierte Apps“. Deine Einstellungen bleiben in `%APPDATA%` in Ordnern, die mit „Lunox“ anfangen. Soll alles weg, lösch sie auch.

## Selbst bauen

Du brauchst Windows mit 64 Bit, [Rust](https://rustup.rs) und die Visual Studio Build Tools:

```powershell
cargo build --release --locked
```

Das Setup entsteht mit [Inno Setup 7](https://jrsoftware.org/isinfo.php) aus den Skripten in [setup](setup). Der ganze Bau steht in [programm.yml](.github/workflows/programm.yml).

## Lizenz

Copyright (C) 2026 Lutrix09

Lunox Files ist freie Software unter der [GNU General Public License, Version 3](LICENSE) (GPL-3.0-only). Du darfst es benutzen, verändern und weitergeben. Gibst du es weiter, auch verändert, gilt dafür dieselbe Lizenz, und der Quelltext gehört dazu. Es gibt keine Garantie.

Der Name Lunox und die Logos gehören nicht dazu. Eine veränderte Fassung braucht einen eigenen Namen und ein eigenes Logo, muss sagen, dass sie verändert wurde, und Lutrix09 als Urheber des Originals nennen. Das sind zusätzliche Bedingungen nach Abschnitt 7 der GPL.

Die 24 Hintergrundbilder in app/res/hg sind selbst gemacht, gerechnet mit dem Shader aus Lunox OS, shader/bilder.wgsl. Für sie gilt dieselbe Lizenz.

Schriften, Vorlagen und Pakete anderer behalten ihre eigenen Lizenzen: [app/res/lizenzen/pakete.txt](app/res/lizenzen/pakete.txt). Alle Bilder zeigen erfundene Daten.
