# pcdeck Privacy Notice

> Version reflecting the decisions of 2026-12-07. We recommend review by a qualified lawyer before publishing.
> Effective date: `<first publication date>` (the day this document is first published in the distribution repository) · Document version: draft 2

## 1. In one line

**The maker of pcdeck does not receive your information.** pcdeck has no account, no sign-in, and no telemetry (collection and sending of usage information), and every record the app creates is stored only on this PC.

## 2. What pcdeck does not collect

pcdeck does not ask for personal information such as your name, email, or phone number. It does not send usage statistics, error reports, advertising identifiers, or device identifiers to the maker. Telemetry is off, and there is no feature to turn it on.

## 3. Communication the app makes

pcdeck communicates with the outside on its own in only the three cases below. The following text is the original wording of pcdeck's product rule, and the app is built and tested against this rule.

> The only external communications **the app makes on its own** are three: ① update checks (can be turned off in settings — it only **reads** the list and installer files from a public repository used only for distribution, carries no pcdeck information, and makes zero requests when turned off) ② communication with devices the user has connected ③ **reading events from a private Google Calendar address that the user entered themselves** (off by default, zero requests once the address is removed).
>
> The request in ③ is read-only (GET), carries no pcdeck information in its body or query (the only headers we set are `User-Agent: pcdeck` and `Accept: text/calendar`), and connects directly without going through a proxy.

In plain words:

### ① Update checks
- When on, pcdeck connects once a day to a public GitHub repository used only for distribution to see whether a new version exists. It is on by default and can be turned off in [Settings > Update check]. When off, this connection is zero.
- No pcdeck information is sent. However, because of how internet connections work, **GitHub can see this PC's IP address, and the distributor can see the total number of times the list was downloaded.** GitHub handles this information under GitHub's own privacy policy.
- New versions are never installed automatically. Installing always requires you to press the button.

### ② Communication with devices you connected
- pcdeck exchanges encrypted data only with **your other PCs** that you connected yourself with a 6-digit code and approval on both sides. You can disconnect at any time.
- What is exchanged: PC status (memory, disk, and so on), the work mode list, cleanup summaries, and, if the receiving side has allowed it, requests to wake another PC on its behalf (this version has no cleanup, work mode, restart, or sleep requests). To wake a connected PC, pcdeck stores that PC's network device address (MAC) on this PC.
- pcdeck does not discover or control devices you have not connected. The maker has no path to see your PC or send it commands.

### ③ Reading Google Calendar events
- Off by default. Only when you paste your Google Calendar private iCal address yourself and turn it on does pcdeck **read** events from that address.
- No pcdeck information is included. However, **Google can see the IP address the request comes from.**
- The address you paste is stored on this PC, encrypted with Windows' per-user data protection. Once you remove the address, requests are zero.
- Anyone who knows a private iCal address can see the calendar's events. Do not share it with others.

## 4. What is not pcdeck's communication

The following are not pcdeck's communication.

- **[Get it again from the Store]** **opens** the relevant page of the Microsoft Store app. pcdeck sends no request to the Store, and any communication after that belongs to the Microsoft Store.
- **Turning off privacy-related Windows settings** (diagnostic feedback frequency and typing/inking personalization for your account) is a feature that **reduces** what Windows sends. It is unrelated to pcdeck's own sending and does not increase it.
- Buttons such as **[Open Google Calendar] and [Open YouTube Music]** open a fixed address in your default browser. Any communication after that belongs to the browser.
- **Exporting a summary and saving the history CSV** only save a file to a location you choose. You decide whom to give that file to; pcdeck has no feature to send it by messenger, email, or server.

## 5. Communication by components that are not pcdeck (disclosed, not hidden)

pcdeck's dashboard screen runs on the **WebView2 runtime**, which Microsoft distributes and updates. pcdeck blocks this runtime's external connections through its settings, but testing found one connection that could not be blocked.

- **After you type on the keyboard in the dashboard**, the WebView2 runtime sometimes loads a Microsoft account component and opens an encrypted connection to a Microsoft 365 service address.
- This connection is not a request made by pcdeck, and pcdeck's code has no part that sends information over it. However, because the connection is encrypted, pcdeck cannot see what is exchanged.
- This connection is subject to Microsoft's privacy policy. We re-check it whenever a new WebView2 runtime version is released.

## 6. What is stored on this PC

pcdeck stores the following in your data folder (`%LOCALAPPDATA%\pcdeck`). This information does not leave this PC.

| What is stored | How long it is kept |
|---|---|
| Memory, disk, and CPU measurements | 30 days |
| Records of running programs; pcdeck's own memory records | 14 days |
| Claude Code session status signals | 7 days |
| Alerts, device connection attempts, disk cleanup scan results, work mode run records | 90 days |
| Action log (what was done, when, and by whom) | 180 days (some lines, such as the single install-time line, are kept until uninstall) |
| Windows setting change records (value before and after) | Not deleted while any change is still applied (needed for undo). 365 days after everything is undone |
| Quarantine ledger | 90 days after a file is restored or permanently deleted |
| Settings, connected devices and their keys, calendar address (encrypted), work modes | Until you delete them |

- **The record of Windows settings changed by pcdeck (value before and after) exists only in the database on this PC.**
- This PC's device name and serial number, and user names mixed into startup item or scheduled task names, are not put into records, logs, or exported files.
- The Claude Code connection only receives work status signals (working, waiting for input, done, and so on) from Claude Code on this PC. Viewing session memory only reads and shows files on this PC, and files not on the allow list (for example, key files) are never opened.
- Files moved to the quarantine folder are your files. pcdeck never deletes them automatically just because time has passed.

## 7. Deleting your data

- Records and settings can be deleted item by item inside pcdeck.
- **Uninstalling pcdeck does not delete your data folder or the quarantine folder.** The folder still contains your connected device keys and the encrypted calendar address. Before giving this PC to someone else, disconnect your devices before uninstalling and delete the `%LOCALAPPDATA%\pcdeck` folder yourself.
- Deleting the data folder yourself cannot be undone, and after it you can no longer undo Windows settings changed by pcdeck through pcdeck. We recommend pressing [Settings & history > Change history > Undo all] before deleting it.

## 8. Children

pcdeck does not collect anyone's personal information, so it does not collect children's information either. There is no age limit. However, pcdeck has actions that cannot be undone, such as removing apps and emptying the Recycle Bin, so **children should use it together with a parent or guardian.**

## 9. When this notice changes

If the app's communication changes (for example, a new communication is added), we update this notice first and only then release the feature. The changes and the effective date are written in the change log of the distribution repository and in the "What's new" section of the app's update screen, at least 7 days before the effective date (at least 30 days before for changes unfavorable to users).

## 10. Contact

Contact: pcdeck's dedicated email `<contact email — to be added>` — please report privacy or security issues to this email, not on a public board.

---

Related: [Disclaimer](DISCLAIMER.en.md) · [Terms of Use](TERMS.en.md) · 한국어: [PRIVACY.ko.md](PRIVACY.ko.md)

If the Korean and English versions differ in meaning, the Korean version prevails.
