; Setup fuer Lunox Files, uebersetzt mit Inno Setup 7: ISCC /DExe=<Pfad der fertigen exe> /DSymbol=<Pfad von app/res/lunox-files.ico> files.iss
#define Name "Lunox Files"
#define Kennung "Lunox-Files"
; Neben seinen eigenen Namen, die tragen einen Zusatz je Konto. Aeltere Files kennen ihn noch nicht.
#define Sperre "Local\Lunox-Files"
; Beendet auch Files neben der Uhr. Sonst zeigen Ordner und Win+E danach auf eine exe, die es nicht mehr gibt
#define VorDemEntfernen "--zuruecksetzen"
; Dieselben vier Stellen wie in app/src/system.rs (spots): Ordner oeffnen, Win+E
#define WinE "CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\"
#define Klassen "Folder\shell\open|Folder\shell\explore|" + WinE + "opennewwindow|" + WinE + "open"
#include "lunox.iss"

[Setup]
; Bilder im Fenster des Setups
WizardImageFile=seite.png
WizardSmallImageFile=klein.png
WizardSmallImageBackColor=none
; Ohne diese Zeilen kaeme im dunklen Windows das Standardbild von Inno Setup
WizardImageFileDynamicDark=seite.png
WizardSmallImageFileDynamicDark=klein.png
WizardSmallImageBackColorDynamicDark=none
