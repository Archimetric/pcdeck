# pcdeck Disclaimer

> Version reflecting the decisions of 2026-12-07. We recommend review by a qualified lawyer before publishing.
> Effective date: `<first publication date>` (the day this document is first published in the distribution repository) · Document version: draft 2

Please read this notice before using pcdeck. pcdeck does more than show the state of your PC: **when you choose to, it actually changes your PC.** This notice lists what it changes and which changes cannot be undone.

## 1. This program changes Windows settings for your account

pcdeck changes the following only when you select an item and press [Apply].

- **13 Windows settings for your account** — settings that apply only to the Windows account you are signed in with. pcdeck does not change settings of other user accounts or settings that need administrator rights to change.
- **Startup programs** — turns on or off the programs that start with Windows when you sign in.
- **Scheduled tasks for your account** — runs, stops, turns on or off, and deletes scheduled tasks created by your account. A deleted task can be registered again from the definition pcdeck saved.
- **Making cloud files online-only** — switches files of a sync app installed on this PC (for example, OneDrive) to "online-only" to free up disk space. Files you switch can be opened only while you are connected to the internet.
- **Removing Store apps** — removes Microsoft Store apps installed for your account.
- **Disk cleanup** — deletes temporary files that are rebuilt automatically (caches) right away, and moves other files to the quarantine folder. It can also empty the Recycle Bin.
- **Memory cleanup** — reduces the memory held by open apps without closing them, or asks apps you select to close normally. It never force-closes an app.
- **Claude Code settings** — after you review a preview and approve it, adds or removes the pcdeck entry in the Claude Code settings file on this PC.
- **Connecting your own devices** — another PC of yours that you connected yourself can see this PC's status and, if you gave it permission, ask this PC to wake another PC on the same network. In this version, another PC cannot ask this PC to run cleanup, apply a work mode, restart, or sleep (if that is added later, each will have to be allowed separately on the receiving PC, off by default, and this document will be updated first).

pcdeck **does not ask for administrator rights.** It does not perform actions that need administrator rights; it only explains them. Nothing is changed by default. If you install pcdeck and never press [Apply], your Windows settings stay as they are.

## 2. Risky items run only after a warning, and only when you run them

Items marked as risky do not run immediately. A warning window first states what you will lose, and the item runs only if you press [Run] in that window. Risky items cannot be run by a schedule, by automation, or by a request from another connected device.

Run an item only after you have read and understood its warning. When you confirm a warning and run the item, the result is your choice.

## 3. Some actions cannot be undone

pcdeck uses undoable methods by default (the quarantine folder, saving the previous value before a change). However, **the following actions cannot be undone.** For these items, the first line of the warning window says "This cannot be undone."

| Action | What you lose when you run it |
|---|---|
| Removing a Store app | The app is deleted from this PC, and the data the app saved in its own folder is deleted with it. You must download the app again from the Microsoft Store; pcdeck does not restore it. Deleted app data does not come back even if you download the app again. |
| Emptying the Recycle Bin | The files in the Recycle Bin are deleted. pcdeck cannot restore them. |
| Deleting crash dump files for your account | The record files left when a program crashed are deleted. You lose the material for investigating the cause of the problem. |
| Deleting caches directly | Only temporary files that are rebuilt automatically are targeted, but the deleted files themselves cannot be recovered. The related program can be slower the next time it opens, or ask you to sign in again. |
| Closing an app | pcdeck asks the app to close normally, so the app asks whether to save. If you choose to close without saving in that window, your unsaved work is lost. |

Also note:

- **Windows settings changed by pcdeck stay as they are after you uninstall pcdeck.** To undo them, press [Settings & history > Change history > Undo all] before uninstalling.
- Windows Update or other programs can change the same settings again. When pcdeck detects this it shows "Reverted by Windows", but it cannot prevent it.

## 4. Create a restore point yourself before making changes

pcdeck does not create Windows restore points. Before changing Windows settings, **we recommend that you create a restore point yourself in Windows [System Protection].** Also back up important files separately. A restore point does not recover personal files such as your documents and photos.

## 5. Provided as is

pcdeck is provided free of charge and **as is**. We do not guarantee that it works as expected on every PC, that it is free of errors, or that it fits a particular purpose. The memory, disk, and CPU values and the cleanup suggestions shown on screen are estimates for reference.

To the extent permitted by law, the maker of pcdeck is not liable for damage caused by using pcdeck. **However, this sentence does not exclude liability for damage caused by the maker's intentional misconduct or gross negligence, or any liability that cannot be excluded by law.** See the [Terms of Use](TERMS.en.md) for details.

## 6. Not affiliated with other companies

pcdeck is made by an individual and is not affiliated with or endorsed by Microsoft, Anthropic, or Google. Windows and Microsoft Store are trademarks of Microsoft, Claude and Claude Code are trademarks of Anthropic, and Google Calendar is a trademark of Google.

## 7. Contact

Contact: pcdeck's dedicated email `<contact email — to be added>` — please report privacy or security issues to this email, not on a public board.

---

Related: [Privacy Notice](PRIVACY.en.md) · [Terms of Use](TERMS.en.md) · 한국어: [DISCLAIMER.ko.md](DISCLAIMER.ko.md)

If the Korean and English versions differ in meaning, the Korean version prevails.
