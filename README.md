<p align="center"><img src=".github/bilder/kopf-en.webp" width="100%" alt="Lunox Files. File manager with a search across all fixed drives."></p>

<p align="center"><b>English</b> &nbsp;·&nbsp; <a href="README.de.md">Deutsch</a></p>

A file manager that finds things while you type and shows right in the list what eats your disk. Part of the [Lunox family](https://github.com/LunoX-OS), works on its own.

<p><a href="https://github.com/LunoX-OS/files/releases/latest/download/Lunox-Files-Setup.exe"><img src=".github/bilder/laden-en.webp" height="44" alt="Download Lunox Files"></a></p>

**Available for Windows 11, 64-bit.** Windows 10 is not tested. The app speaks German only for now. Free, no account, no ads.

## What's inside

- **Search across all fixed drives** while you type.
- **Folder sizes** right in the list.
- **Tabs and preview:** several folders in one window, the content next to them.
- **Replaces Explorer** if you want it to. One switch turns it on, the same switch brings Explorer back.
- **Your look:** Files follows the color, size and style you set in [Lunox Deck](https://github.com/LunoX-OS/deck), if you use it.

Good to know if Files replaces Explorer: If the program file disappears, for example because an antivirus deletes it, folders only open again once you reinstall Files or remove it in Windows under “Installed apps”.

## What goes online

Only one thing: at most once a day, Files asks GitHub if there is a new version. GitHub sees your IP address and the name of the app. It never downloads or starts anything by itself. You can switch this check off in the settings. To make the search fast, Files keeps a list of the file names on your fixed drives. That list stays on your PC.

## Tell me what you think

Lunox Files is brand new. Tell me how you like it, bad news included. One sentence is enough.

**[Write a review](https://github.com/LunoX-OS/files/issues/new?template=1-review.yml)** &nbsp;·&nbsp; **[Report a bug](https://github.com/LunoX-OS/files/issues/new?template=2-bug.yml)** &nbsp;·&nbsp; **[Share an idea](https://github.com/LunoX-OS/files/issues/new?template=3-idea.yml)**

You need a free GitHub account, and what you write there is public. No account? Leave a comment on [TikTok](https://www.tiktok.com/@lunox_os).

## Check your download

Lunox Files is not signed, because a certificate costs money every year. So Windows will probably say “Unknown publisher” or “Windows protected your PC”. Before you click on **More info** and **Run anyway**, open PowerShell in your download folder:

```powershell
Get-FileHash Lunox-Files-Setup.exe
```

The result has to match the number in `SHA256SUMS.txt` on the [release page](https://github.com/LunoX-OS/files/releases/latest). With the [GitHub CLI](https://cli.github.com) you can also check that GitHub built this file from this source code:

```powershell
gh attestation verify Lunox-Files-Setup.exe --repo LunoX-OS/files
```

If your antivirus complains, don't switch it off. Check the number and [tell me what it said](https://github.com/LunoX-OS/files/issues/new?template=2-bug.yml). If you are not sure, don't run it.

## Update and remove

Quit Lunox Files, including the icon next to the clock if there is one. Then download the new setup and run it. Your settings stay.

After an update, your firewall may ask about Lunox Files again and block it until you answer, because the file has changed. The Avira firewall did that when I tested Lunox Deck. Check the number of the new setup first, as described above, then decide for yourself.

To remove Lunox Files, open “Installed apps” in Windows. Your settings stay in `%APPDATA%` in folders that start with “Lunox”, delete them too if you want everything gone.

## Build it yourself

You need 64-bit Windows, [Rust](https://rustup.rs) and the Visual Studio Build Tools:

```powershell
cargo build --release --locked
```

The setup is made with [Inno Setup 7](https://jrsoftware.org/isinfo.php) from the scripts in [setup](setup). The whole build is in [programm.yml](.github/workflows/programm.yml).

## License

Copyright (C) 2026 Lutrix09

Lunox Files is free software under the [GNU General Public License, version 3](LICENSE) (GPL-3.0-only). You may use, change and share it. If you share it, changed or not, the same license applies and the source code has to come with it. There is no warranty.

The name Lunox and the logos are not part of that. A changed version needs its own name and logo, has to say that it was changed, and has to name Lutrix09 as the author of the original. These are additional terms under section 7 of the GPL.

The 24 background images in app/res/hg are self-made, rendered with the shader from Lunox OS, shader/bilder.wgsl. The same license applies to them.

Fonts, templates and packages by others keep their own licenses: [app/res/lizenzen/pakete.txt](app/res/lizenzen/pakete.txt). All pictures show made up data.
