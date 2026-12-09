English | [한국어](README.ko.md)

# pcdeck

[![License: GPL-3.0](https://img.shields.io/badge/License-GPL--3.0-blue.svg)](LICENSE)

A slim status bar at the top of your Windows screen, plus a dashboard for looking after your own PC. It shows what is using your memory, lets you switch the PC into a work mode and back, and frees space or memory in ways you can undo.

![pcdeck: the bar, the deck, and the dashboard](assets/screenshots/hero-en.png)

## Download

Get `pcdeck-setup.exe` from the [latest release](../../releases/latest) and check its SHA-256 against the release notes. The installer is not code-signed yet, so Windows SmartScreen may show "Windows protected your PC" the first time — choose **More info → Run anyway** only if the checksum matches. Installed copies check for updates once a day (you can turn this off), and every update is verified with pcdeck's own signature before it is offered.

## What it is

pcdeck has three parts.

- **Bar** — a small always-on-top bar at the top center of your screen (or a one-line strip across the whole width). It never takes focus and is drawn at exactly the size you see, so it does not swallow clicks meant for other windows.
- **Deck** — click the bar (or rest the pointer on it) and a compact panel of tiles opens below it. It closes by itself shortly after the pointer leaves, unless you pin it.
- **Dashboard** — a full window, opened from the deck or the tray icon, for the heavier jobs: work modes, memory freeing, storage cleanup, Windows settings, tools, and your other PCs.

What the bar can show, left to right:

- **Memory** as a percentage of *commit charge* (how much memory Windows has promised out of what it can back), with a colored dot and the words Normal / Caution / Danger, so it never relies on color alone.
- **Work mode** — the active mode and how long it has been on.
- **Claude Code** — a chip with the number of open Claude Code sessions and whether they are working, waiting for your input, or done. It appears only when Claude Code is found on the PC.
- **Timer** — time left on a running timer.
- **Next event** — your next event, when it is within 60 minutes.
- **Music** — the title of what is playing (Windows media controls), when something is playing.
- **Free disk space** — an optional chip such as `C: 170 GB`; it also appears on its own when space runs low.
- A one-line notice that drops below the bar, for example "Turn on Class mode? [Turn on] [Later]".

## Features

### Bar

![The bar](assets/screenshots/bar-en.png)

The chips above, in a pill shape or as a strip. You can choose which monitor it sits on. Tray menu and a global shortcut let you hide it at any time, and it steps aside for full-screen apps. If pcdeck closes unexpectedly 3 times within 3 minutes, the next start comes up in safe mode without the bar.

### Deck

![The deck](assets/screenshots/deck-en.png)

A grid of tiles:

- **System** — rings for memory (commit charge), CPU, and disk usage, a memory trend line, and the lowest free memory in the last 5 minutes.
- **Today** — today's events from your work-mode schedule and, if you connect it, Google Calendar.
- **Music** — title, artist, progress, and previous / play-pause / next for whatever Windows reports as playing.
- **Timer** — start, pause, resume, and cancel.
- **Claude Code** — session count by state. pcdeck only shows state; approving or denying stays in Claude Code.
- **Work modes** — one-click buttons (Class, Recording, Dev, and your own) with Undo while a mode is on, plus **Free memory**.
- **Top apps** — the five apps using the most memory.
- **Notes** — a quick note box. Notes are not encrypted, so do not put passwords or keys in them.
- **Mark lag** — records the moment something stuttered.

### Home

![Home](assets/screenshots/home-en.png)

Memory (commit charge) gauge, system-drive free space, the top 5 apps by memory, Claude Code sessions with the processes each one started (and a warning for duplicate servers), and **My history**: memory, disk, and CPU trends over 24 hours, 7 days, or 30 days, kept only on this PC for up to 30 days. Gaps in the record stay gaps; nothing is filled in. **Export summary** shows the whole file before saving it, so you can send it by hand if you want.

### Work modes

![Work modes](assets/screenshots/modes-en.png)

A mode is a saved set of changes applied together: apps to close, apps to put in efficiency mode, a power plan, and keeping the screen awake. You can edit the built-in ones or create your own.

- Nothing is pre-checked. Only the apps you choose are touched.
- **Preview** shows exactly what will happen before **Apply**; **Undo** restores what it can (restoring an app starts it again; it cannot bring back unsaved work).
- Apps ask to close normally; if one does not close in time, it is left alone, never force-closed.
- Optional start conditions only show a notice: memory pressure, a chosen app starting, or a weekly schedule with a heads-up before it begins. Auto-apply is off unless you turn it on, and it counts down so you can cancel.
- A run history lists what each run did and lets you undo or resume an undo.
- The **Always-protected apps** list is shown here (see Safety).

### Free memory

![Free memory](assets/screenshots/optimize-en.png)

A manual, two-step button:

1. **Keep apps open, move unused memory out** — trims the memory apps are not using right now. No app is closed. This lowers memory in use but barely changes commit charge, and the screen says so. It warns against this during meetings or recording and asks once more before running.
2. **Close the heavy apps you picked** — asks the apps you chose to quit normally, so each can ask you to save first.

You see commit charge and memory in use before and after, and step 1 is measured again a few minutes later to show whether the memory grew back. It never runs by itself, on a schedule, or by remote request.

### Storage

![Storage](assets/screenshots/storage-en.png)

- A 7-day trend of free space on the system drive.
- **Scan** looks only at file names, sizes, and modified times, and changes nothing. It checks fixed places (temporary folders, known caches, cloud folders); you can also search your user folder for large files and folders, or pick a folder yourself.
- Results are grouped by cause: files apps recreate themselves, local copies of cloud files, work folders, large files you can download again, other large files, and things Windows manages (shown, not selectable).
- A **cleanup preview** comes before anything runs. Files apps recreate are deleted right away; everything else is **moved to the quarantine vault**, never deleted. A few items cannot be restored (the Recycle Bin and your account's crash dumps), so they need an extra warning confirmation.
- **Quarantine vault** — everything moved is kept with a ledger so you can restore it. Permanent deletion happens only from **Empty the vault**, after you review the list and total and type a confirmation phrase.
- **Cloud (online-only)** — for sync apps installed on the PC, turn local copies into online-only files to free space. The files stay in the cloud, and files you marked "Always keep" are skipped. The freed space is measured again afterwards. OneDrive is the one that has been checked; other apps are marked experimental and ask for one more confirmation.

### My devices

![My devices](assets/screenshots/devices-en.png)

Connect your own PCs to each other without any server.

- Pair two PCs with a **6-digit code** and an **8-character confirmation value** you compare on both screens; both sides must approve. You can disconnect at any time.
- See each device's state (connected / on, waiting for sign-in / no response / disconnected) and its status.
- **Wake** a connected PC with Wake-on-LAN, directly or through another of your PCs on the same network.
- Permission per device: view only, up to wake relay, or up to control. You can lower it later.
- Mark one PC as "main". This is only a label on your screen, not a server.
- By default pcdeck accepts connections only on a shared-address-space (VPN-style) address; accepting connections on your home router's network is a separate switch, off by default.

pcdeck does not discover or control devices you have not connected yourself, and it has no remote-desktop feature.

### Tools

![Tools](assets/screenshots/tools-en.png)

- **Startup apps** — turn startup entries on or off, see the memory each one's running processes use, and open its file location. pcdeck itself, Claude Code, terminals, and other protected apps are locked. Entries that need administrator rights, or are set by policy, are view-only.
- **Scheduled tasks** — run, stop, turn on or off, and delete tasks created by your own account. A deleted task is saved first and can be registered again from the "Deleted tasks" list. Built-in Windows tasks and other accounts' tasks are view-only.
- **Built-in apps** — remove Microsoft Store apps for your account, with a note when reinstalling from the Store has not been verified. Reinstall from the history.
- **About this PC** — processor, memory, graphics, drives, and Windows build. The device name and serial number stay hidden until you reveal them.

### Windows settings

![Windows settings](assets/screenshots/winset-en.png)

A short catalog of **13 settings for your own Windows account** (keyboard repeat, menu delay, show file extensions or hidden files, color mode, transparency, and similar), grouped by category, with search and tag filters.

- Nothing is selected or changed at the start.
- Each item shows the current value and the new value, what you lose, how to undo it, and when it takes effect.
- Items carry a grade: Safe, Caution, or High risk (marked for security, cannot be undone, or boot and stability). High-risk items open a separate warning window that lists what you lose; Cancel is the default.
- **Change history** records every change and offers Undo for one item, one batch, or all of them.
- If Windows changes one of your settings back (after an update, for example), pcdeck tells you. It never re-applies by itself.
- Settings that need administrator rights are not offered.

### Settings

![Settings](assets/screenshots/settings-en.png)

Display theme and language, update check (on by default, can be turned off), hide the bar from screen sharing and recordings, **presentation mode** (app names show as ●●●, alerts become a color on the bar), bar shape, monitor, free-disk chip, a notice when Windows settings change back, the Google Calendar address, **Claude Code connection** (preview the exact lines pcdeck adds to the Claude Code settings file, connect, disconnect), safe mode, and the built-in disclaimer, privacy, and terms documents.

The dashboard also has a **Diagnostics** tab with pcdeck's own memory use over time, what the PC lets it measure, and collector statistics.

### Themes

![Light theme](assets/screenshots/theme-light-en.png)

Dark (default), Light, or Auto (follows the Windows app mode). Windows high contrast takes priority over whichever theme you choose. The change applies to the bar, deck, and dashboard at once, without a restart. Status never relies on color alone.

## Safety principles

- **Only cleanups you can undo.** Files an app recreates are the only thing deleted directly. Everything else moves to the quarantine vault with a ledger and can be restored. The few exceptions (the Recycle Bin and your account's crash dumps) are marked as impossible to undo and need an extra warning confirmation.
- **Protected apps are never touched.** Claude Code, Node, terminals, video-meeting apps, recording and streaming apps, pcdeck itself, core Windows and security apps, anything they started, and anything that hosts them. The app you are using at that moment is skipped, and if pcdeck cannot tell whether something is protected, it is protected. You can add to the list but cannot remove the built-in entries.
- **No force-quitting.** pcdeck asks apps to close like you would. If a save dialog is waiting, you answer it.
- **No administrator rights needed**, and pcdeck does not offer actions that need them. Apps running as administrator are left alone.
- **No pagefile tuning and no registry "cleaning" or "optimizing".** The only Windows settings it changes are the 13 per-account ones above, each off until you choose it and each undoable.
- **High-risk items get a second, explicit warning** that says what you would lose.
- **Nothing runs on its own that closes apps or changes settings** unless you opt in, and automatic mode start counts down so you can cancel.
- **Escape hatches for the bar:** the tray menu, a global shortcut, and safe mode after repeated crashes.
- pcdeck watches its own memory use too: about 12 MiB with the dashboard closed, measured on one development PC.

## Privacy

pcdeck has **no telemetry**: no account, no usage statistics, no error reports. Everything it records stays on your PC.

The app makes only three kinds of network connection by itself:

1. **Update check** — once a day, it reads a public GitHub repository to see whether a new version exists. It can be turned off in Settings, and then makes no requests. It sends no pcdeck information (GitHub can see your IP address), and it never installs anything without you pressing the button.
2. **Your own connected devices** — encrypted traffic only with PCs you paired yourself with a 6-digit code and approval on both sides.
3. **Your Google Calendar private address** — off by default. Only if you paste your private iCal address and turn it on, pcdeck reads events from it. It sends nothing of pcdeck's and connects directly, without a proxy.

Details: [Privacy notice](docs/r13/legal/PRIVACY.en.md).

## Requirements

- Windows 10 or Windows 11, 64-bit (x64).
- **Microsoft Edge WebView2 Runtime**, which draws the dashboard. If it is missing, the bar still works and the dashboard will not open.
- Standard user rights are enough.

## Build from source

You need the Rust toolchain (1.95 or newer, edition 2024) for Windows, and a C compiler that Cargo can find, because SQLite is built from source and bundled. The Python tools use only the standard library.

```powershell
cargo build --release -p pcdeck -p pcdeck-hook
```

This builds the app (`pcdeck.exe`) and the Claude Code relay (`pcdeck-hook.exe`) in `target\release\`.

External Rust crates are limited to three, pinned to exact versions: `windows`, `webview2-com`, and `rusqlite` (with bundled SQLite). Everything else, including JSON, is written in this repository.

To build a copy you can hand to other people, use the release script:

```powershell
python tools/build_release.py --setup
```

It maps your local paths (home folder, Cargo home, repository, Rust sysroot) to generic names, builds the app, the relay, and the installer, refuses test-only features, then scans the results for values specific to the build machine and checks the PE debug paths before writing `RELEASE-SHA256.txt`. If a leak is found it fails and writes nothing.

Other checks:

```powershell
cargo test -j 2
python tools/check_encoding.py
python tools/check_licenses.py
python tools/check_forbidden_calls.py
```

## Themes & languages

- Themes: Dark (default), Light, Auto. Windows high contrast always wins.
- Languages: 한국어 and English. The default follows the Windows display language; you can switch in Settings.

## Disclaimer

pcdeck can change your PC when you ask it to. Please read these first:

- [Disclaimer](docs/r13/legal/DISCLAIMER.en.md)
- [Privacy notice](docs/r13/legal/PRIVACY.en.md)
- [Terms of use](docs/r13/legal/TERMS.en.md)

## License

pcdeck is released under the [GNU General Public License v3.0](LICENSE).

## Third-party notices

Licenses and copyright notices for the components that are built into pcdeck or used to build it are in [THIRD_PARTY_NOTICES](THIRD_PARTY_NOTICES).
