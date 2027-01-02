<p align="center"><img src=".github/bilder/kopf-de.webp" width="100%" alt="Lunox Files. Dateien und Ordner, mit Suche über alle festen Laufwerke."></p>

<p align="center"><a href="README.md">English</a> &nbsp;·&nbsp; <b>Deutsch</b></p>

Dateien finden, während du tippst, und direkt in der Liste sehen, was deinen Speicher frisst. Gehört zur [Lunox-Familie](https://github.com/LunoX-OS), läuft aber auch allein.

<p><a href="https://github.com/LunoX-OS/.github/releases/latest/download/Lunox-Setup.exe"><img src=".github/bilder/laden-de.webp" height="44" alt="Lunox herunterladen"></a></p>

Der Knopf lädt ein Setup für alle Lunox-Programme. Öffne die Datei und kreuz Lunox Files an, dazu, was du sonst noch magst. Um den Quelltext oben auf dieser Seite musst du dich nicht kümmern.

**Zum ersten Mal hier?** [Schritt für Schritt vom Herunterladen bis zum ersten Start](https://github.com/LunoX-OS/.github/blob/main/profile/README.de.md#so-kommst-du-an-lunox)

**Verfügbar für Windows 11 mit 64 Bit (Intel oder AMD).** Windows 10 ist nicht getestet. Kostenlos, ohne Konto, ohne Werbung.

## Was drinsteckt

- **Suche über alle festen Laufwerke**, während du tippst.
- **Ordnergrößen** direkt in der Liste.
- **Tabs und Vorschau:** mehrere Ordner in einem Fenster, der Inhalt daneben.
- **Ersetzt den Explorer**, wenn du das willst. Ein Schalter macht es an, derselbe Schalter holt den Explorer zurück.
- **Dein Aussehen:** dieselben Looks wie in Deck, auch ohne Deck wählbar. Farbe, Größe und Stil übernimmt Files aus [Lunox Deck](https://github.com/LunoX-OS/deck), falls du es benutzt.

Gut zu wissen, wenn Files den Explorer ersetzt: Verschwindet die Programmdatei, etwa weil ein Virenscanner sie löscht, öffnen sich Ordner erst wieder, wenn du Files neu installierst oder in Windows unter „Installierte Apps“ entfernst.

## Was ins Netz geht

Nur eins: Files fragt höchstens einmal am Tag bei GitHub nach, ob es eine neue Version gibt. GitHub sieht dabei deine IP-Adresse und den Namen des Programms. Geladen oder gestartet wird dabei nichts. Die Nachfrage kannst du in den Einstellungen abschalten. Damit die Suche schnell ist, merkt sich Files die Dateinamen deiner festen Laufwerke in einer Liste. Sie bleibt auf deinem PC.

## Sag mir, wie du es findest

Lunox Files ist ganz neu. Schreib mir, wie du es findest, auch wenn dich etwas nervt. Ein Satz reicht.

**[Meinung schreiben](https://github.com/LunoX-OS/files/issues/new?template=1-review.yml)** &nbsp;·&nbsp; **[Fehler melden](https://github.com/LunoX-OS/files/issues/new?template=2-bug.yml)** &nbsp;·&nbsp; **[Idee vorschlagen](https://github.com/LunoX-OS/files/issues/new?template=3-idea.yml)**

Du brauchst dafür ein kostenloses GitHub-Konto, und was du dort schreibst, ist öffentlich. Kein Konto? Schreib einen Kommentar auf [TikTok](https://www.tiktok.com/@lunox_os).

## Download prüfen

Edge hält den Download vielleicht erst einmal zurück und sagt, die Datei werde „häufig nicht heruntergeladen“. So geht es jeder neuen Datei, die noch kaum jemand geladen hat. Über die drei Punkte neben dem Eintrag in der Download-Liste kannst du sie behalten.

Lunox Files ist nicht signiert, denn ein Zertifikat kostet jedes Jahr Geld. Windows sagt deshalb wahrscheinlich „Unbekannter Herausgeber“ oder „Der Computer wurde durch Windows geschützt“. Bevor du auf **Weitere Informationen** und **Trotzdem ausführen** klickst, prüf, ob du die richtige Datei hast. So geht das: Öffne deinen Download-Ordner, klick mit der rechten Maustaste auf eine freie Stelle und wähle den Eintrag mit „Terminal“. In das Fenster, das aufgeht, kopierst du diese Zeile und drückst Enter. Sie ändert nichts, sie rechnet nur eine Prüfzahl aus, die praktisch nur diese eine Datei hat:

```powershell
Get-FileHash Lunox-Setup.exe
```

Das Ergebnis muss mit der Zahl in `SHA256SUMS.txt` auf der [Release-Seite](https://github.com/LunoX-OS/.github/releases/latest) übereinstimmen. Das Setup baue ich auf meinem eigenen PC. Willst du dich darauf nicht verlassen, kannst du es aus diesem Quelltext [selbst bauen](#selbst-bauen).

Schlägt dein Virenschutz an, schalte ihn nicht ab. Prüf die Zahl und [schreib mir, was gemeldet wurde](https://github.com/LunoX-OS/files/issues/new?template=2-bug.yml). Wenn du unsicher bist, starte die Datei nicht.

## Aktualisieren und entfernen

Beende Lunox Files ganz, auch neben der Uhr, falls dort ein Symbol ist. Dann lade das neue Setup und starte es, deine Einstellungen bleiben.

Nach einem Update kann deine Firewall noch einmal nach Lunox Files fragen und das Programm so lange blockieren, weil sich die Datei geändert hat. Beim Testen von Lunox Deck hat die Firewall von Avira das getan. Prüf erst die Zahl vom neuen Setup, wie oben beschrieben, und entscheide dann selbst.

Los wirst du Lunox Files in Windows unter „Installierte Apps“. Deine Einstellungen bleiben in `%APPDATA%` in Ordnern, die mit „Lunox“ anfangen. Dahin kommst du, wenn du `%APPDATA%` oben in die Adresszeile des Explorers schreibst und Enter drückst. Soll alles weg, lösch diese Ordner auch.

## Selbst bauen

Du brauchst Windows mit 64 Bit, [Rust](https://rustup.rs) und die Visual Studio Build Tools:

```powershell
cargo build --release --locked
```

Das Setup entsteht mit [Inno Setup 7](https://jrsoftware.org/isinfo.php) aus den Skripten in [setup](setup). Das gemeinsame Setup packt die Setups aller Programme zusammen, [sein Skript liegt hier](https://github.com/LunoX-OS/.github/tree/main/setup).

## Lizenz

Copyright (C) 2026 Lutrix09

Alle Rechte vorbehalten. Der Quelltext liegt hier, damit du sehen kannst, was Lunox Files macht. Du darfst Lunox Files benutzen, den Code lesen und ihn für dich selbst bauen und ändern. Weitergeben darfst du es nicht, auch nicht verändert, und der Code darf nicht in etwas stecken, das du veröffentlichst oder verkaufst, außer ich erlaube es dir schriftlich. Auf diese Seite verlinken darfst du immer. Es gibt keine Garantie. Der ganze Text steht in [LICENSE](LICENSE).

Was hier bis Lunox 1.1 unter der GPL-3.0 veröffentlicht wurde, bleibt unter der GPL-3.0.

Die 24 Hintergrundbilder in app/res/hg sind selbst gemacht, gerechnet mit dem Shader aus Lunox OS, shader/bilder.wgsl. Für sie gilt dieselbe Lizenz.

Schriften, Vorlagen und Pakete anderer behalten ihre eigenen Lizenzen: [app/res/lizenzen/pakete.txt](app/res/lizenzen/pakete.txt). Alle Bilder zeigen erfundene Daten.
