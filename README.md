# Jatayu

**A private assistant for everything you do.**

https://github.com/user-attachments/assets/a8d50b7c-cfbe-44e7-a051-aed9b2603351

<p align="center">
  <a href="https://github.com/harigov/jatayu/releases/latest/download/Jatayu_aarch64.dmg"><img src="docs/assets/download-macos.svg" alt="Download for macOS (.dmg)" height="60"></a>
  <a href="https://github.com/harigov/jatayu/releases/latest/download/Jatayu_x64-setup.exe"><img src="docs/assets/download-windows.svg" alt="Download for Windows (.exe)" height="60"></a>
  <a href="https://github.com/harigov/jatayu/releases/latest/download/Jatayu_amd64.deb"><img src="docs/assets/download-linux.svg" alt="Download for Linux (.deb)" height="60"></a>
</p>
<p align="center"><sub>
  macOS 11+ on Apple silicon · Windows x64, also as an
  <a href="https://github.com/harigov/jatayu/releases/latest/download/Jatayu_x64_en-US.msi">.msi</a> ·
  Linux x86_64 with glibc 2.38+, also as an
  <a href="https://github.com/harigov/jatayu/releases/latest/download/Jatayu_x86_64.rpm">.rpm</a> or
  <a href="https://github.com/harigov/jatayu/releases/latest/download/Jatayu_amd64.AppImage">AppImage</a><br>
  Free and open source · <a href="#install-a-release">Opening an unsigned build</a> ·
  <a href="https://github.com/harigov/jatayu/releases">All releases</a>
</sub></p>

*The launch film (2:42): a week with Sam Weatherby, an illustrator in Lisbon.
Jatayu plans their week, talks through a podcast and a novel, takes meeting
notes, drafts a reply to a client, and reads proposals in their files before
calling them on a walk.*

## Overview

Jatayu keeps your journal, notes, tasks, mail, calendar, library, feeds,
money, screen time, files and health in one encrypted vault on your own
computer. An assistant works across all of it: in every app it opens beside
what you are looking at, and it writes morning, evening and weekly briefs. It
is a desktop app for macOS, Windows and Linux, built from a Rust core, a
[Tauri 2](https://tauri.app) shell and a Svelte interface.

- **Private and encrypted.** Everything is sealed under a key that only your
  password unlocks. There is no telemetry, analytics or update check.
- **Fully local, if you want it.** The assistant uses the model provider you
  choose, or models running on your own machine, speech and voice included.
- **Yours to take elsewhere.** Most of what you keep exports to Markdown,
  iCalendar, CSV and OPML.
- **Free and open source,** under the [MIT licence](#licence).

> **Status: alpha.** Expect rough edges, and expect things to change between
> releases. **Back up your vault**
> before you rely on it, with Settings → Backup (see
> [Backups and restore](#backups-and-restore)).

This README is for people who want to **self-host** Jatayu or **work on it**.
If you only want to use it, start with the project website (its source is in
[`site/`](site/)). For *why* things are built the way they are, read
[`docs/design.md`](docs/design.md) and the per-feature notes in
[`docs/plans/`](docs/plans/). Jatayu is MIT-licensed: see [Licence](#licence).

**Words used here:**

- **Vault:** the folder (or Postgres database) that holds your data behind one
  password.
- **Sealed:** encrypted under the vault's key (see
  [Network and privacy](#network-and-privacy)).
- **Decision model:** a model that does not write. It is shown a message and
  your mail categories and picks one. It runs on this computer or at a
  provider.
- **Tailnet:** the devices on your Tailscale network.
- **Household server:** one `jatayu serve --multi-user` holding several
  people's private vaults.

**Contents:** [Overview](#overview) · [What's in it](#whats-in-it) ·
[Install a release](#install-a-release) · [First run](#first-run) ·
[Where your data lives](#where-your-data-lives) ·
[Updating and uninstalling](#updating-and-uninstalling) ·
[Self-hosting](#self-hosting) (with
[a home server and laptop, step by step](#home-server-and-laptop-step-by-step)) ·
[Configuring and operating](#configuring-and-operating) (AI models, chat, MCP,
backups, privacy, [ports and environment variables](#ports-and-environment-variables)) ·
[Building](#building) · [Contributing](#contributing) ·
[Project layout](#project-layout)

## What's in it

Thirteen apps share one vault, one password and one lock. They are listed here
in the order the app bar shows them. An app is hidden when the vault's storage
backend cannot hold its data, and any app except Journal can be switched off
for a vault.

| App | What it does |
|---|---|
| Overview | A dashboard of cards you pick from every app: priorities, tasks for today, where the week went, mail to follow up, money this month, health today and more |
| Notes | Named notes with tags and pins. They export as Markdown with YAML front matter, which drops into Obsidian |
| Todo | Projects, tasks and subtasks, as a list or a board by status (Backlog, Todo, Doing, Blocked, Done, plus Cancelled once a task is cancelled). Capture takes one line: `Book the flights #travel !high ~1h30 @fri @16:30` |
| Calendar | Day, week and month views of your own time blocks, read-only iCalendar subscriptions, and writable Google, Microsoft and CalDAV calendars |
| Library | Shelves whose kinds are data. New vaults start with Books, Movies, TV Shows, Music, Games, Articles, Podcasts, Audiobooks, Restaurants, Recipes, Drinks, Places and Contacts |
| Mail | IMAP/SMTP accounts with a unified inbox, a split inbox, sorting by a decision model, writing help, snooze and send later |
| Feed | RSS, Atom and JSON Feed, Hacker News, newsletters already in Mail, and podcasts with an Up Next queue and a player |
| Money | Accounts linked through Plaid with keys you bring, or kept by hand from OFX/QFX/CSV. It has budgets, cash flow and net worth. *Not yet tried against a real Plaid account* |
| Screen time | Which app or site had your attention, from this computer, a GNOME Shell extension, the browser extension and the phone |
| Files | A folder of ordinary files (`~/Jatayu` by default) with a sealed catalogue, and a reader for PDF, EPUB, Markdown and text |
| Health | Activity, sleep, vitals, medications, meals and records, from phone automations or an Apple export. *Not yet tried against a real phone or export* |
| Journal | Rich-text entries with photos and video, in several journals, with tracker chips for habits, doses and mood |
| Assistant | One long conversation. In every other app it opens as a rail beside the app and sees what is on screen |

**The assistant** is off until a Medium model is set in Settings → Models (see
[AI models](#ai-models)). It is always called "Jatayu", because the wake word
is trained on that name.

- **Tools.** About two hundred, across the apps. A message sent from the rail
  carries what is on screen: the open email, task or week.
- **Background work.** Routines, the morning, evening and weekly briefs, and
  background jobs (research, watching something for changes, a longer
  project) run in the background service, not in a window, and only while the
  vault is unlocked.
- **Off by default:** Dreaming (reviews of your day, week and month that leave
  proposals waiting for your yes), the talk key (Ctrl+Alt+A), the wake word,
  web lookups and headless-browser control.
- **On by default:** writing help on selected text in any app
  (Ctrl+Alt+Space) and voice typing (Ctrl+Alt+M).
- **Meeting notes** are desktop only. When a calendar call with other
  attendees starts, the app asks before recording. It transcribes locally or
  with your provider and deletes the audio once the note is written.
- **From elsewhere:** chat and voice calls over your own Matrix homeserver
  ([Chat and calls](#chat-and-calls-over-matrix)), and MCP connections to
  services such as Slack, Linear or GitHub
  ([MCP](#mcp-agents-in-and-connections-out)).

Press `?` in any app for its keyboard shortcuts. All of them are defined in
`ui/src/lib/shortcuts.svelte.ts`.

## Install a release

These links always download from the newest release. Older builds are on the
[Releases page](https://github.com/harigov/jatayu/releases). Releases are built
by hand; the version is in each release's title.

| Platform | Download | Notes |
|---|---|---|
| macOS 11 or later, **Apple silicon only** | [`.dmg`](https://github.com/harigov/jatayu/releases/latest/download/Jatayu_aarch64.dmg) | No Intel build |
| Windows, **x64 only** | [`-setup.exe`](https://github.com/harigov/jatayu/releases/latest/download/Jatayu_x64-setup.exe) · [`.msi`](https://github.com/harigov/jatayu/releases/latest/download/Jatayu_x64_en-US.msi) | Downloads WebView2 during install if it is missing |
| Linux, **x86_64 only**, glibc 2.38 or newer (Ubuntu 24.04, Debian 13, Fedora 39 or newer) | [`.deb`](https://github.com/harigov/jatayu/releases/latest/download/Jatayu_amd64.deb) · [`.rpm`](https://github.com/harigov/jatayu/releases/latest/download/Jatayu_x86_64.rpm) · [`.AppImage`](https://github.com/harigov/jatayu/releases/latest/download/Jatayu_amd64.AppImage) | Needs the runtime libraries below |

Each release carries every installer twice, with the same bytes: under the
name these links use, and under a name with the version in it. If a link
fails, take the installer from the Releases page or build from source (see
[Building](#building)).

There are no ARM builds for Linux or Windows, and the phone apps are not
released (see [Phones](#phones)). On Linux, the `.deb` depends on
`libwebkit2gtk-4.1-0`, `libgtk-3-0`, `libayatana-appindicator3-1`,
`libvulkan1`, PipeWire (`libpipewire-0.3-0`) and ALSA (`libasound2`). The
`.rpm` depends on `webkit2gtk4.1`, `gtk3`, `vulkan-loader`, `pipewire-libs`
and `alsa-lib`.

**Check the download.** Every release carries
[`SHA256SUMS.txt`](https://github.com/harigov/jatayu/releases/latest/download/SHA256SUMS.txt) and a GitHub
build attestation for each file. The attestation is the check that still means
something if the release page itself were tampered with.

```sh
sha256sum -c SHA256SUMS.txt --ignore-missing
gh attestation verify <file> --repo <owner>/<repo>   # the repository the release belongs to
```

**Open an unsigned build.** Nothing is signed with an Apple or Microsoft
certificate yet (the macOS app is only ad-hoc signed), so each system asks you
to confirm once:

- **macOS.** Drag Jatayu to Applications. If it is refused at first launch,
  allow it under System Settings → Privacy & Security → **Open Anyway** (on
  older macOS, right-click the app and choose **Open**). If macOS still
  refuses, run `xattr -dr com.apple.quarantine /Applications/Jatayu.app`.
- **Windows.** SmartScreen warns about an unknown publisher. Choose
  **More info**, then **Run anyway**.
- **Linux.** Use one of these:

  ```sh
  sudo apt install ./Jatayu*.deb            # Debian, Ubuntu
  sudo dnf install ./Jatayu*.rpm            # Fedora
  chmod +x Jatayu*.AppImage && ./Jatayu*.AppImage
  ```

**Browser extension.** Releases also carry the browser extension for Chrome
(and Edge or Brave), Firefox and Safari.
[`extensions/browser/README.md`](extensions/browser/README.md) says how to load
each one. Connect it from Settings → Screen time → Connect a browser.

## First run

The first screen has two tabs: **Set up a new Jatayu** and **Connect to an
existing one**. A phone only ever gets Connect.

Setting up asks who will use the vault ("Just me", or "Me and others" for a
household server where each person has a private vault), whether you will use
it from phones and other computers, its name, and a password of at least 8
characters. **The password cannot be recovered or reset**: a recovery code is
offered only for a vault on a household server. Under **Advanced** you can
choose Postgres storage instead of the default SQLite folder, or turn
encryption off after an explicit confirmation.

A six-step setup follows: AI, You, Accounts, Apps, Devices, Done. Any step can
be skipped, and skipped steps become a "Finish setting up" card on Home.
Settings → General → **Run setup again** reopens it without undoing anything.
On macOS, the app asks for microphone and system-audio permission the first
time you use meeting notes or voice.

**Locks and background work.** There are two locks. The **screen lock** hides
the window, after 15 minutes by default (Ctrl/Cmd L locks now). The **vault
lock** forgets the key. Its timer defaults to never, and quitting always
forgets the key. Background work (routines, jobs, mail sync, chat) runs only
while the vault is unlocked, so a vault lock stops it until somebody unlocks
again. Closing the window hides it while the tray icon is showing (the
default); quit from the tray. The app does not start itself at login. Opening
a vault at boot without a password is opt-in, and keeps the key in the OS
keychain. On Linux, the tray icon needs a StatusNotifier host (on GNOME, the
AppIndicator extension).

## Where your data lives

| | Linux | macOS | Windows |
|---|---|---|---|
| **Data folder:** the default vault, and downloaded models in `models/` | `$XDG_DATA_HOME/jatayu` (`~/.local/share/jatayu`) | `~/Library/Application Support/app.Jatayu-Vault.Jatayu` | `%APPDATA%\Jatayu Vault\Jatayu\data` |
| **Settings folder:** this computer's settings | `$XDG_CONFIG_HOME/jatayu` (`~/.config/jatayu`) | the same folder as the data folder | `%APPDATA%\Jatayu Vault\Jatayu\config` |
| **Cache:** decrypted copies of open files, upload staging, the document index (sealed) and other scratch | `$XDG_CACHE_HOME/jatayu-*` (`~/.cache/jatayu-*`) | `~/Library/Caches/jatayu-*` | `%LOCALAPPDATA%\jatayu-*` |

- **The settings folder** holds `last-vault` (the path of the vault to open),
  the mail search index, the Matrix chat store, the server's certificate and
  key, `devices.json`, `server.json`, `mcp.json`, `web.json`, `remotes.json`
  and per-machine settings. On Linux and Windows it is a folder of its own. On
  macOS the platform gives it the same Application Support folder as the
  default vault, so these files sit beside the vault's.
- **The Files folder** (`~/Jatayu` unless you chose another) holds plain files
  outside the vault.
- **The OS keychain**, under the service name `app.jatayu.Jatayu`, holds
  auto-unlock keys and the tokens for servers this copy has paired with.

The desktop app opens the vault named in `last-vault` if it still exists, or
else the default folder. The setup screen shows the path but does not let you
change it. The `jatayu` CLI takes `--vault DIR` (`-C`) or `JATAYU_VAULT`.

## Updating and uninstalling

**Updating.** There is no auto-updater and no update check. Back up, then
install the new release over the old one. A 1.0 vault is format 2 with schema
version 1, and a build refuses a vault it does not understand, so
**downgrades are not supported**: an older build refuses a vault a newer one
has touched. A server you built is updated by rebuilding it: see
[Updating a server you built](#updating-a-server-you-built).

1.0 cannot open vaults or restore backups made before 1.0. Point new backups
at an empty place.

**Uninstalling.** Removing the package (apt, dnf, Windows Apps, or dragging
Jatayu.app to the Trash) leaves your data behind. To remove everything, also
delete the data folder, the settings folder and the `jatayu-*` cache folders
above; `~/Jatayu` if you set up Files; the keychain entries under
`app.jatayu.Jatayu`; and, if installed, the GNOME extension
`~/.local/share/gnome-shell/extensions/screentime@jatayu.app` and
`~/.config/jatayu/screentime-gnome.json`. For a locally built binary, run
`make undesktop-entry`.

## Self-hosting

### Choose a setup

| Setup | How | Listens on | Who can read the data |
|---|---|---|---|
| One desktop | Install and set up | loopback only | this computer |
| Desktop shared with your devices | Settings → Vault → Share on the network | `7397`, TLS | the desktop, which holds the key. Clients hold a device token and no data |
| Headless server, one vault | `jatayu serve` | `7397`, TLS | the server, while the vault is unlocked |
| Household server | `jatayu serve --multi-user --root DIR` (Unix only) | `7397`, TLS | each vault is sealed under its owner's key and opened only when that person signs in |

Any of these can also serve the interface to browsers on your tailnet
([Browser access](#browser-access-over-tailscale)), and any vault can keep its
records on [Postgres](#a-vault-on-postgres). Phones are clients of a desktop
that shares its vault or of a server; they keep no copy.

A machine that serves a vault can read it, because it holds the key. A
Postgres host only ever sees ciphertext and the
[clear index columns](#network-and-privacy). Those are two different trust
models.

### Get the `jatayu` binary

The installers contain only the desktop app. The `jatayu` CLI, which is also
the server, must be built from source. It does not need the webview or the
audio headers:

```sh
git clone <repository URL> jatayu && cd jatayu
cargo build --release --locked -p jatayu-cli                       # target/release/jatayu
cargo build --release --locked -p jatayu-cli --features decisions  # adds local decision models and Qwen3-ASR
sudo install -m 755 target/release/jatayu /usr/local/bin/
```

- **Toolchain:** rustup (`rust-toolchain.toml` pins 1.99 and rustup installs
  it), a C/C++ compiler and CMake. On Linux, also `pkg-config` and
  `libdbus-1-dev` (the keychain support links libdbus). On Debian or Ubuntu:
  `sudo apt install git curl build-essential cmake pkg-config libdbus-1-dev`,
  plus `libclang-dev libvulkan-dev glslc spirv-headers` for
  `--features decisions`.
- **`--features decisions`** builds llama.cpp from source. On Linux that also
  needs libclang (`libclang-dev`; Fedora `clang-devel`), the Vulkan headers,
  SPIRV-Headers and `glslc`, or a Vulkan SDK from
  `export VULKAN_SDK=$(scripts/vulkan-sdk.sh ~/.cache/vulkan-sdk)`. Without
  it, a server sorts mail with a provider's model.
- **Downloads:** the build fetches a prebuilt sherpa-onnx library (about
  20 MB) for local speech, unless `SHERPA_ONNX_LIB_DIR` or
  `SHERPA_ONNX_ARCHIVE_DIR` is set. `scripts/sherpa-archives.sh` downloads the
  archive and checks it against a pinned SHA-256.
- **`--web`** needs the built interface, which takes Node 22.12 or newer:
  `npm --prefix ui ci && npm --prefix ui run build` writes `ui/dist`. `serve`
  looks for it in a `ui` folder beside the binary, then in the checkout it
  was built from. Once the binary lives elsewhere, pass
  `--web-ui /path/to/checkout/ui/dist` (or set `JATAYU_WEB_UI`).

`jatayu --help` lists every command, and `--help` on any one explains it. A
server operator mostly needs `init`, `serve`, `backend`, `backups`, `restore`,
`users` and `admin`. `jatayu do <tool> '<json>'` runs any assistant tool
without a model, and `jatayu do --list` lists them. While another process (the
app, or `serve`) holds a vault, the CLI opens it **read-only**: listing,
searching, exporting, `check` and `backup` still work.

### Home server and laptop, step by step

The common case: a Linux machine at home serves one vault, and your laptop
(and later your phone) connects to it.

1. **Build and install the binary** on the server
   ([above](#get-the-jatayu-binary)).
2. **Configure the assistant before you serve.** A computer paired from
   `serve --pair` is trusted like a phone. It can use everything, but it
   cannot change where data is sent: model endpoints and keys, the backup
   destination and its keys, the server an existing mail account or
   connection points at, and the devices the chat bot trusts. The server
   refuses each, saying it can be changed only from "a computer of your
   own". So set the vault up in the desktop app on the laptop first, and
   configure these there. The backup destination travels with the vault and
   the server keeps using it, so a bucket is simplest. Then press **Back up
   now** in Settings → Backup.
   If you want the apps but no assistant, backups or chat, skip this and make
   an empty vault in step 4 with
   `jatayu --vault /srv/jatayu/vault init --name "Home"`.
3. **Make a folder** owned by the account that will run the server (not
   root: the assistant's browser tool refuses to start as root):
   `sudo install -d -o "$USER" -m 700 /srv/jatayu`
4. **Put the vault there**, from the backup:
   `jatayu restore <backup> /srv/jatayu/vault --files-to /srv/jatayu/files`
   (`<backup>` is the bucket URL or a folder you copied across).
5. **Open the firewall** for TCP 7397 (for example
   `sudo ufw allow 7397/tcp`). Being found on the local network also needs
   mDNS (UDP 5353).
6. **Pair the laptop.** Run `jatayu --vault /srv/jatayu/vault serve --pair`.
   It prints a pairing link and a QR code, good once for five minutes. On the
   laptop, open the command palette, choose **Use a vault on another
   computer**, paste the link and enter the vault's password (on a fresh
   install, use the first screen's **Connect to an existing one**). The link
   alone adds nothing: the server checks the password before it adds the
   laptop. The first client to connect unlocks the vault. Stop the server
   with Ctrl-C.
7. **Run it as a service** ([below](#run-it-as-a-service)), so it comes back
   after a reboot. It comes back **locked**: the first client to connect
   unlocks it.
8. **Pair more devices** while it runs: `jatayu --vault /srv/jatayu/vault
   pair`, as the account running the service, prints a fresh link and QR
   code.

### Serve one vault

```sh
jatayu --vault /srv/jatayu/vault serve --pair   # prints a pairing link and a QR code
jatayu --vault /srv/jatayu/vault pair           # another link, from a server already running
```

| `serve` flag | Default | What it does |
|---|---|---|
| `--listen ADDR` | `0.0.0.0` | Address to answer on |
| `--port N` | `7397` | Port to answer on |
| `--pair` | off | Print a pairing link and a QR code. The code is good once, for five minutes |
| `--no-remote-unlock` | off | Refuse to unlock over the network. Give the password at start |
| `--no-tls` | off | TLS is terminated by a reverse proxy |
| `--mcp`, `--mcp-listen ADDR[:PORT]` | off | Also serve the MCP endpoint (see [MCP](#mcp-agents-in-and-connections-out)) |
| `--web`, `--web-ui DIR` | off | Also serve the interface to browsers on your tailnet |
| `--keychain` | off | Unlock with the key the desktop app stored for auto-unlock |
| `--multi-user` | off | Serve several people's vaults (needs `--root`) |

- **Unlocking.** The server starts **locked** unless `JATAYU_PASSWORD` (or
  `--password`) is set, and the first client to connect may unlock it.
  `--keychain` on a headless machine with no keychain warns and stays locked.
- **Pairing and TLS.** The server makes its own self-signed certificate, and
  the link carries its fingerprint, which the client pins:
  `jatayu://pair?host=HOST:7397&fp=<sha256>&code=<one-time>&name=<vault>`.
  Codes are 8 characters, and five failed attempts lock pairing for ten
  minutes. Device tokens are stored only as hashes and expire after 30 days
  unused.
- **Behind a reverse proxy,** use `--no-tls`. The link then pins nothing, and
  clients require HTTPS with a publicly trusted certificate, so the proxy must
  hold a real one.
- **What runs.** Everything a desktop would run in the background: routines,
  jobs, mail sync, Matrix links, and calendar and feed refreshes. They wait
  until the vault is unlocked.
- **Local socket.** On Unix, `serve` also opens an owner-only socket at
  `$XDG_RUNTIME_DIR/jatayu-<hash>/vault.sock` (or under the temp directory)
  and prints its path as "Local socket". The CLI's own commands do not use it
  yet; `curl` can (see [Chat and calls](#chat-and-calls-over-matrix)).
- **Stopping.** Ctrl-C and SIGTERM shut down in order: the server waits for a
  running routine (press Ctrl-C again to force), then flushes and locks.

### Run it as a service

No service unit ships with the repository. These are examples for systemd.
Set `User=` to the account that owns `/srv/jatayu`.

```ini
# /etc/systemd/system/jatayu.service -- one vault
[Unit]
Description=Jatayu
After=network-online.target
Wants=network-online.target

[Service]
User=you
ExecStart=/usr/local/bin/jatayu --vault /srv/jatayu/vault serve
Restart=on-failure
TimeoutStopSec=300

[Install]
WantedBy=multi-user.target
```

Start it with `sudo systemctl enable --now jatayu`, and read what it prints
with `journalctl -u jatayu`. `TimeoutStopSec` gives a running routine time to
finish on the way down.

For a household server, use this `[Service]` section instead:

```ini
[Service]
User=you
ExecStart=/usr/local/bin/jatayu --root /srv/jatayu --runtime /run/jatayu serve --multi-user
RuntimeDirectory=jatayu
RuntimeDirectoryMode=0700
LoadCredentialEncrypted=jatayu-system-key:/etc/credstore.encrypted/jatayu-system-key
Restart=on-failure
TimeoutStopSec=300
```

`RuntimeDirectory` makes `/run/jatayu` in memory while the service runs. The
`LoadCredentialEncrypted` line opens the system vault at boot without
`admin unlock`. Make the credential first, because the unit will not start
while the file is missing:

```sh
sudo install -d -m 700 /etc/credstore.encrypted
jatayu --root /srv/jatayu admin export-key \
  | sudo systemd-creds encrypt --name=jatayu-system-key - /etc/credstore.encrypted/jatayu-system-key
```

Run `jatayu users` and `jatayu admin` as the same account, with the same
`--root` and `--runtime /run/jatayu`.

### Connect a desktop or phone

On a fresh install, choose **Connect to an existing one** on the first screen
and paste the link, or scan the QR code on a phone. A desktop that already has
its own vault: open the command palette and choose **Use a vault on another
computer** (it opens Settings → Vault). **Stop using the other computer**
switches back. A desktop sharing its vault adds another computer from
Settings → Vault → Share on the network → *Add a phone or computer*.

**To pair another device**, run `jatayu pair` on the machine holding the vault,
as the same account. It asks whatever is serving the vault (the desktop app
with sharing on, or `jatayu serve`) for a link and a QR code, good once for
five minutes; only one code is live at a time. `--vault` picks the vault
(default: the one the app last opened), `--host box.tailnet.ts.net` puts a
different address in the link, `--desktop` pairs another desk of yours rather
than a phone, and `--link-only` prints just the link. Every pairing also asks
for the vault's password on the new device: a link someone saw over your
shoulder is not enough.

A link names this machine's tailnet address when it has one, then its home
network address. Sharing in the app answers on every network unless you pick
one address, and if the address you picked is gone (a different Wi-Fi, say)
it answers on every network until it is back.

Servers announce themselves on the local network as `_jatayu._tcp.local.`
over mDNS (pairing still needs the link). Clients also probe tailnet peers on
7397: an untagged peer signed in as the same Tailscale user can be paired with
just the code.

The device token goes into the OS keychain (on Linux, a Secret Service). If a
desktop has no keychain, connecting is refused rather than writing the token
to a file. On Android, which has no keychain the library can reach, the token
goes in `tokens.json` in the app's private storage. There is **no offline
mode**: a client keeps no copy, and shows only the connect screen when the
server is unreachable. Client and server must speak the same protocol version
(3 for 1.0), so keep them on the same release.

### Browser access over Tailscale

1. In the Tailscale admin console, turn on MagicDNS and HTTPS certificates
   (once per tailnet).
2. On the serving machine, run `sudo tailscale set --operator=$USER` (once per
   machine).
3. On a desktop, turn on Settings → Vault → **Open in a browser**. On a
   headless server, build the interface
   (`npm --prefix ui ci && npm --prefix ui run build`) and run
   `jatayu --vault DIR serve --web --web-ui ui/dist`.
4. Open `https://<machine>.<tailnet>.ts.net:7400/` and sign in with the vault
   password.

Web access binds only this machine's Tailscale addresses, so it is never
reachable through Funnel or `tailscale serve`. By default it admits only
devices signed in as the same Tailscale user; other logins can be allowed in
`web.json`, where `"allowUnlock": false` lets a browser prove who you are
without unlocking a locked vault. Sessions last an hour idle and twelve hours
at most, and all end when the vault locks.

Jatayu talks to the open-source `tailscaled` over its Unix socket
(`TS_SOCKET` overrides the path), so Windows and the macOS App Store build of
Tailscale are not supported. Adding a Google or Microsoft account from a
browser does not work on a personal server. Design:
[`docs/plans/web-access.md`](docs/plans/web-access.md).

### A household server

One process serves several people's vaults, each sealed under its owner's
key. Nobody's vault is open at start: each opens when its owner signs in, and
the machine keeps no key that could open any of them. This setup is Unix only.
`--root` and `--runtime` are global flags (or `JATAYU_ROOT`,
`JATAYU_RUNTIME`). Pass the same values to `users` and `admin` as to `serve`.
If you copied commands from the app's household guide, add the same `--root`
(and `--runtime`) to each one; without `--root` they fail with "this needs
--root".

```sh
sudo install -d -o "$USER" -m 700 /srv/jatayu
R="--root /srv/jatayu --runtime /run/jatayu"
jatayu $R admin init                  # the system vault; asks for an administrator passphrase
jatayu $R admin backup-key init       # once: backups wait for this; write the code down
jatayu $R serve --multi-user          # runs in the foreground: do the rest in a second shell (or start the unit)
jatayu $R admin unlock                # after each start, unless a systemd credential holds the key
jatayu $R users add sam --name "Sam" --host <address clients use>
jatayu $R users list
jatayu $R pair --user sam             # a link adding another device of Sam's; asks Sam's password
```

`/run/jatayu` exists only under the unit's `RuntimeDirectory`
([Run it as a service](#run-it-as-a-service)). Trying it by hand, use
`--runtime "$XDG_RUNTIME_DIR/jatayu"` instead. Start the server once before
inviting anybody.

- **People.** `admin init --adopt VAULT [--handle H] [--name N]` adopts an
  existing personal vault as the first person and administrator (password from
  a prompt or `JATAYU_ADOPT_PASSWORD`). `users add` prints an enrolment link,
  a QR code and a code, valid 3 days (`--days`, up to 90); the person chooses
  their own password and gets a recovery code. Then there are `users disable`,
  `enable`, `remove --yes`, `usage [--month YYYY-MM]` and `limits` (usage
  caps; `quota_reached` when one is hit).
- **Administration.** `admin token` prints a token for the Settings → Server
  page on a desktop; it reaches only the admin routes. Backups start only
  after `admin backup-key init`. Then `admin backups status|run|verify`,
  `admin restore-user` and `admin restore-server` cover them.
- **Unlocking at boot.** `admin export-key` prints the system vault's key for
  `systemd-creds encrypt` (see [Run it as a service](#run-it-as-a-service)).
  At boot the server reads it from `$CREDENTIALS_DIRECTORY/jatayu-system-key`.
- **Scratch.** Give `--runtime` a memory-backed directory (systemd's
  `RuntimeDirectory=jatayu` gives `/run/jatayu`). The server warns if it is on
  a persistent disk.
- **Restarts.** After a restart every vault stays locked until its owner's
  device returns its key half. `<root>/server/notify.json` can send a
  contentless notice by ntfy or SMTP. The certificate in `<root>/server/tls`
  is never regenerated on its own, because a new one would unpair everybody.
- **Restrictions.** The server's HTTP client reaches public addresses only, and
  stdio MCP connections are refused. Gmail sign-in redirects to the server's
  web-access address, so it needs `--web`. Build with `--features decisions`
  for local decision models.

Design: [`docs/plans/multi-user.md`](docs/plans/multi-user.md).

### A vault on Postgres

```sh
jatayu --vault ~/hosted init --backend postgres \
  --set url=postgresql://user:password@host:5432/database \
  --set schema=jatayu
jatayu --vault ~/hosted backend                           # show the settings (never secrets)
jatayu --vault ~/hosted backend --set url=postgresql://…  # a rotated password or a moved server
```

- The URL is sealed under the vault key; `JATAYU_DATABASE_URL` overrides it.
  The schema defaults to `jatayu`, not `public`.
- TLS is required for any host other than loopback, unless the URL says
  `sslmode=disable`. The certificate is checked against the platform trust
  store, so a self-signed database certificate must be trusted by the OS.
- With **Supabase**, use the session connection string (port 5432), not the
  transaction pooler (6543).
- The vault still has a local folder holding the header, the lock, the search
  index and the **attachments**, so a second machine opening the same database
  does not get the attachments.
- Jatayu's backups refuse Postgres vaults; the database host backs them up.
  This backend has been tried out but never relied on.

### Updating a server you built

Back up first. Then build the tag of the release your desktop and phones run,
with the same `--features` as before, and restart:

```sh
git fetch --tags && git checkout v<version>
cargo build --release --locked -p jatayu-cli
sudo install -m 755 target/release/jatayu /usr/local/bin/
npm --prefix ui ci && npm --prefix ui run build   # only if you serve --web
sudo systemctl restart jatayu
```

Update the desktop app and phones at the same time. A client on a different
protocol is refused, with "update the older of the two", until both match.

## Configuring and operating

These apply to every setup, a single desktop included.

### AI models

Settings → Models has seven slots. Keys are sealed in the vault and sent only
to the endpoint they were saved for.

| Slot | Used for | If unset |
|---|---|---|
| Large | research jobs | research runs on Medium |
| Medium | conversations, routines, dreams, meeting and mail summaries | the assistant is off |
| Small | quick asks, mail sorting, reply chips, auto-drafts | not done (reply chips use Medium) |
| Decision | sorting mail into your own categories | Small sorts mail, into the five inbox tabs |
| Speech to text | meeting notes, voice, calls | nothing turns speech into text, so meeting notes cannot be switched on |
| Voice | spoken answers | the assistant cannot be talked to |
| Pictures | making images | nothing can make a picture |

- **One protocol.** Every chat model is reached over the OpenAI
  chat-completions API. The presets are OpenAI, Google and OpenRouter (every
  slot); Anthropic (chat and decision slots only); Local (everything on this
  computer, with chat through Ollama at `http://localhost:11434/v1`; LM Studio
  is at `http://localhost:1234/v1`); and Custom (any OpenAI-compatible
  server, slot by slot).
- **Plain `http://` is refused unless the address is loopback,** so an Ollama
  on another machine needs HTTPS or a tunnel. Loopback endpoints need no key.
  Reasoning effort is unset by default, so nothing is sent.
- **Local models** are downloaded in Settings → Models, each pinned by URL,
  size and SHA-256, from github.com and huggingface.co. They include speech
  recognisers (Parakeet V3, Whisper Turbo, Qwen3-ASR), decision models (d3
  lite, nano, mini), voices (Phonon, Kokoro) and image models (FLUX.2 klein,
  Z-Image Turbo, through sd-cli). They live in the data folder's `models/`
  (inside the default vault's folder, or beside a vault kept elsewhere).
  Backups never include them.
- **Hardware.** The Local preset uses d3 lite under 8 GiB of RAM and d3 nano
  otherwise, and offers pictures only when a graphics card has 6 GiB free.
  llama.cpp runs on Metal on Apple silicon and on Vulkan on Linux (on the card
  when the model fits, otherwise on the CPU). It runs on the CPU on Windows.
  Models unload after 15 minutes idle.

### Chat and calls over Matrix

Settings → Chat connects the assistant to your own homeserver. You give it the
homeserver URL (used exactly as typed, with no `.well-known` lookup), a bot
account, and your own Matrix ID, the only one it answers. The bot connects
out, so no port is opened. Whatever holds the vault answers: the desktop app
or `jatayu serve`.

The bot answers only encrypted messages from the owner devices you pick in
that panel. That list can be changed from the desktop app holding the vault,
over the server's local socket, or from a paired desktop that has just
re-entered the vault password. Phones and browser sessions cannot change it,
and a computer paired with `serve --pair` counts as a phone here. So on a
headless `serve`, set it over the socket, as the account the server runs as,
while the vault is unlocked:

```sh
S=<the "Local socket" path serve printed>         # journalctl -u jatayu, under systemd
H='x-jatayu-protocol: 3'
curl -s --unix-socket "$S" -H "$H" -X POST http://localhost/v1/call/chat_links   # the link's id
curl -s --unix-socket "$S" -H "$H" -X POST http://localhost/v1/call/chat_devices \
  -d '{"id":"<link id>"}'                                                         # your device ids
curl -s --unix-socket "$S" -H "$H" -X POST http://localhost/v1/call/set_chat_trusted_devices \
  -d '{"id":"<link id>","devices":["<device id>"]}'
```

**Calls** use MatrixRTC (FluffyChat 2.10 or newer):

- The homeserver needs a LiveKit SFU and `lk-jwt-service`, which requires
  federation. When the caller's app names no token service, the bot looks for
  one at the homeserver's MSC4143 `rtc/transports` endpoint, then in
  `org.matrix.msc4143.rtc_foci` in `/.well-known/matrix/client`.
- There is no STUN or TURN, so the SFU should advertise a tailnet address, and
  the phone must be on the tailnet.
- A call needs a speech model and a voice.

Details: [`docs/plans/chat.md`](docs/plans/chat.md),
[`docs/plans/calls.md`](docs/plans/calls.md).

### MCP: agents in, and connections out

**Letting an agent use the vault.** The MCP server is off by default. Turn it
on in Settings → Vault ("Let an AI agent use this vault"). It serves
Streamable HTTP at `http://127.0.0.1:7398/mcp` and refuses a browser `Origin`
that is not local. The panel shows the token once:

```sh
claude mcp add --transport http jatayu http://127.0.0.1:7398/mcp \
  --header "Authorization: Bearer <the token>"
```

A client that can only launch a command uses
`{ "command": "jatayu", "args": ["mcp"] }`. `jatayu mcp` is a pipe to the
running listener: it reads the port and token from `mcp.json` and opens no
vault of its own. On a headless machine, `jatayu serve --mcp` starts the
endpoint. If no token exists it makes one and writes it to `mcp-token` in the
settings folder (mode 0600); the token is never printed. `--mcp-listen` on an
address other than loopback warns that traffic is plaintext.

A token is a device: revoke it as you would a phone. The panel can narrow a
token to particular apps, and Money, Screen time, Files and Health tools are
offered only to a token that names those scopes. Delete tools are absent
unless you allow them, and a locked vault lists no tools.

**Letting the assistant use other services.** Settings → Connections makes
the assistant an MCP client. There are presets for Slack, Google Drive,
Linear, GitHub, Paseo, Chrome and Datadog, and any other server can be added by
URL or command. Each tool is set to Allow, Ask or Off. Routines and jobs use
only connections switched on for unattended use. Credentials are sealed in the
vault. A connection that runs a program (stdio) can be created only at the
computer itself, and never on a household server. Design:
[`docs/plans/connections.md`](docs/plans/connections.md).

### Backups and restore

Settings → Backup makes sealed, date-stamped, deduplicated copies every 1, 6,
24 or 168 hours and keeps between 1 and 100 of them. A copy can go to:

- **a folder**;
- **`s3://bucket/prefix`**, signed in with `AWS_*` variables, an `~/.aws`
  profile or a pasted key. S3-compatible services (R2, B2, MinIO, Wasabi) work
  with `--endpoint`;
- **`gs://bucket/prefix`**, signed in with a key file,
  `GOOGLE_APPLICATION_CREDENTIALS` or gcloud's application default
  credentials.

A copy opens with the vault's password. It holds the database, attachments,
mail packs, the chat store, recordings not yet written up and the Files
folder. Unless you leave it out, it also holds the settings folder, including
the paired devices, the server key and the MCP token. It never holds the
models, the mail search index or the keychain key.

```sh
jatayu backups status
jatayu backups run [--to DEST] [--keep N] [--no-config]
jatayu backups list [FROM]
jatayu backups verify [FROM] [--read]       # --read downloads and opens the newest copy
jatayu restore FROM INTO [--snapshot NAME] [--config] [--files-to DIR] [--unencrypted]
```

**Restoring needs the `jatayu` CLI**, which the installers do not include (see
[Get the binary](#get-the-jatayu-binary)). `INTO` must be empty or not exist
yet. `--config` puts the settings back without overwriting existing files, and
`--files-to` puts the Files folder somewhere else. A backup whose header says
"not encrypted" is refused without `--unencrypted`, because anyone who can
write to the destination could have replaced that header.

The desktop app opens only the default folder or the one named in
`last-vault`. To open a restored vault, quit the app, then either move the
restored folder to the default location or point `last-vault` in the settings
folder at it:

```sh
printf '%s' "$HOME/jatayu-restored" > ~/.config/jatayu/last-vault   # Linux; elsewhere, the settings folder above
```

Two other commands look similar but do different jobs. `jatayu backup DIR`
makes a one-off plain copy of the vault folder, still sealed. `jatayu export`
writes **decrypted** Markdown, iCalendar and CSV, and is not a backup.

### Network and privacy

- **No telemetry, update check, crash reporter or analytics.** The webview's
  content security policy allows no outbound connections. Requests that name
  the app carry the User-Agent `Jatayu/<version> (+<repository URL>)`; pages
  fetched to be read say `Mozilla/5.0 (compatible; Jatayu/<version>;
  +<repository URL>)`.
- **Outbound connections happen only for features you use.** The main ones:
  the model, speech, voice and image providers you configured; your mail
  accounts' IMAP/SMTP and OAuth endpoints; Google, Microsoft Graph and CalDAV
  calendars; calendar subscriptions and feeds; remote images for senders you
  allowed; model downloads from github.com and huggingface.co; your backup
  buckets; library look-ups (iTunes, TVMaze, MusicBrainz, Steam, Wikipedia,
  DuckDuckGo, Open Library); weather and air quality (Open-Meteo); maps
  (OpenStreetMap services), Hacker News search, podcast directories, food
  databases and Plaid; the assistant's web search and pages, when switched
  on; your Matrix homeserver and its LiveKit SFU; and the MCP servers you
  connected.
- **At rest.** Your password goes through Argon2id (64 MiB, 3 passes, 4
  lanes) to unwrap a random 256-bit key. Each record is sealed with
  XChaCha20-Poly1305, and attachments in 256 KiB chunks.
- **Not encrypted:**
  - the `vault.json` header (name, backend, KDF parameters, salt, wrapped key,
    lock timers);
  - the clear index columns that queries need: dates, statuses, ids, tracker
    values, mail flags and sizes, money transaction days;
  - the Files folder, which is plain files by design. Health files, and every
    file on a household server, are sealed;
  - exports, and decrypted copies of open files in the cache, which are
    deleted when the vault locks;
  - the settings folder, including the MCP token and the server's private key.
- **What a model provider sees:** the system prompt (your profile, memories,
  skills), the recent part of the conversation (at most 80 messages and
  60,000 characters), what is on screen, and tool results. Mail access is
  switched per account; the assistant always asks before sending, and
  routines can draft but never send. A fully local setup is possible, with a
  loopback LLM and downloaded speech, voice and decision models.

### Ports and environment variables

| Port | What | Bound to |
|---|---|---|
| 7397 | Vault server for paired devices (TLS) | `0.0.0.0` by default |
| 7398 | MCP (plain HTTP) | `127.0.0.1` by default |
| 7399 | Screen-time collectors and the browser extension (desktop app) | `127.0.0.1` |
| 7400 | Web access (HTTPS) | this machine's Tailscale addresses |
| 5353/udp | mDNS announcement as `_jatayu._tcp.local.` | the local network |
| 11434, 1234 | Ollama, LM Studio (not Jatayu's own) | loopback |

| Variable | Meaning |
|---|---|
| `JATAYU_VAULT` | Vault folder for the CLI (`--vault`, `-C`) |
| `JATAYU_PASSWORD` | Vault password for the CLI and `serve` |
| `JATAYU_ROOT`, `JATAYU_RUNTIME` | Household server state and scratch directories |
| `JATAYU_ADOPT_PASSWORD` | Password of the vault adopted by `admin init --adopt` |
| `JATAYU_BACKUP_CODE` | Backup code for `admin restore-user` and `admin restore-server` |
| `JATAYU_WEB_UI` | Built interface for `serve --web` |
| `JATAYU_DATABASE_URL` | Overrides a Postgres vault's stored URL |
| `TS_SOCKET` | Path to `tailscaled`'s socket |
| `CREDENTIALS_DIRECTORY` | Set by systemd; holds `jatayu-system-key` |
| `JATAYU_FORCE_REMOTE=1` | Makes the desktop app reach a server on the same machine over the network, as a client would (for testing) |

## Building

### First change in five minutes

- **Interface only.** Needs only Node 22.12 or newer: no Rust, WebKitGTK or
  CMake. Run `make ui` and open `http://localhost:5273/?unlocked`.
- **Rust.** `make setup`, then `make test ARGS="-p jatayu-core"`.
- **Before a pull request.** `make lint && make test` (see
  [Contributing](#contributing)).

### Prerequisites

| | What you need |
|---|---|
| Every OS | rustup (`rust-toolchain.toml` pins Rust 1.99; the minimum is 1.96). Node 22.12 or newer (CI uses 24, from `ui/.nvmrc`). A C/C++ compiler and CMake. Docker, for the `make test-*` suites |
| Linux | `make setup` runs `scripts/setup-linux.sh` (apt, dnf or pacman). It installs WebKitGTK 4.1, GTK 3, ayatana-appindicator, PipeWire/SPA and ALSA headers, libclang, and the Vulkan headers, SPIRV-Headers and `glslc`. **It does not install CMake.** The desktop app needs a newer PipeWire than Ubuntu 22.04's 0.3.48, so build it on Ubuntu 24.04 or newer, as releases are. On older systems you can still build the `jatayu` CLI. Where there is no `glslc` package or no root, use a Vulkan SDK: `export VULKAN_SDK=$(scripts/vulkan-sdk.sh ~/.cache/vulkan-sdk)` |
| macOS | Xcode's command line tools, made ready with `sudo xcodebuild -license accept && sudo xcodebuild -runFirstLaunch`. `make setup` checks this and installs CMake with Homebrew |
| Windows | No setup script. Before building, set what the release workflow sets, or linking fails with LNK2038: `RUSTFLAGS=-C target-feature=+crt-static`, `LLAMA_STATIC_CRT=1`, `CMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded`, `STATIC_VCRUNTIME=true` |

The first Rust build downloads sherpa-onnx's prebuilt library (about 20 MB),
because `jatayu-server`, a default workspace member, turns local speech on by
default. To build offline, fetch the archive once with
`scripts/sherpa-archives.sh DIR <archive name>` and set
`SHERPA_ONNX_ARCHIVE_DIR=DIR`.

`make setup` installs the Tauri CLI that `make build` and `make dist` use: the
npm package `@tauri-apps/cli`, pinned at 2.12.6 in `ui/package.json`.
`make run` (`scripts/dev.sh`) and the phone builds still call the
**cargo-installed** CLI, so install that too:

```sh
cargo install tauri-cli --version '^2' --locked
```

### Run

```sh
make setup      # system packages, npm packages, the npm Tauri CLI
make run        # the desktop app with hot reload, under a memory cap (JATAYU_DEV_MEM, default 8G)
make ui         # the interface alone in a browser, on a mock backend (needs only Node)
make cli ARGS="list"
```

`make ui` serves `http://localhost:5273` with sample data, and the demo
password is `jatayu`. The mock backend exists only in development builds
outside the Tauri shell. URL switches change how it starts: `?unlocked` skips
the lock screen, `?fresh` starts with no vault (for onboarding),
`?section=<app>` opens an app, `?theme=<name>` forces a theme, and `?mobile`,
`?multiuser` and `?readonly` show those modes. `make run` uses the same port
with `strictPort`, so the two cannot run at once.

`make` on its own lists every target. The Makefile is a thin wrapper over
`scripts/*.sh`, cargo, the Tauri CLI and `npm --prefix ui`, and `ARGS` passes
arguments through.

### Build

```sh
make build      # target/release/jatayu-app, optimised, no installers
make dist       # every installer this platform makes, into target/dist/bundle/ (slow)
```

`make dist` runs the same command as the release workflow (`--profile dist`).
On Linux, unlike CI, it lets Tauri download the AppImage tools without
checksums. Both targets run 8 compiler jobs (one build peaked at 5.6 GB); use
`JOBS=4` on a smaller machine.

On Wayland, an uninstalled binary shows a generic icon, because GNOME finds
icons through a `.desktop` file. `make desktop-entry` registers the binary you
built, and also writes the hidden `app.jatayu.Jatayu.desktop` that the desktop
portals need for global shortcuts and writing help. Re-run it after
`make clean`, and use `make undesktop-entry` to remove it. You may need to log
out once.

### Test

```sh
make test                          # the workspace, then -p jatayu-app, under a memory cap
make test ARGS="-p jatayu-core"    # one crate
npm --prefix ui run check          # Prettier, ESLint, svelte-check, UI tests, types-drift
node ui/scripts/<name>.test.mjs    # one UI test file
make test-speech                   # jatayu-service with speech,decisions: also builds llama.cpp
```

`scripts/test.sh` runs `cargo test` in a systemd user scope capped at
`JATAYU_TEST_MEM` (default 6G) with swap off. `JATAYU_TEST_JOBS` (default 4)
sets build jobs and `JATAYU_TEST_CPU` (default 400%) the CPU quota; macOS gets
the job cap only. `jatayu-app` is not a default workspace member, because it
links the webview, so a plain `cargo test` skips it and `make test` runs it
separately. **`make test` skips `jatayu-app` without saying so** when the
WebKitGTK or Vulkan headers are missing, and whenever `ARGS` is set. CI always
runs it.

Integration suites start throwaway Docker containers and remove them
afterwards:

| Target | Runs against |
|---|---|
| `make test-postgres` | `postgres:16-alpine` on port 55432: the storage conformance suite and schema golden |
| `make test-imap` | Dovecot |
| `make test-smtp` | Mailpit |
| `make test-mail` | Dovecot and Mailpit: the mail sync engine end to end |
| `make test-caldav` | Radicale |
| `make test-matrix` | Conduit: the chat bot end to end |
| `make test-livekit` | a LiveKit server: a call's media |
| `make test-call` | Conduit, nginx, LiveKit and lk-jwt-service, with real speech models from `MODELS_DIR` |

- **Your own Postgres:** set `JATAYU_TEST_DATABASE_URL=postgresql://…/scratch`
  and run `cargo test -p jatayu-store-postgres`. **The named database is
  emptied.**
- **Real models:** tests that need them are `#[ignore]`d *and* gated on
  variables such as `JATAYU_TEST_SPEECH=1`. The first run downloads close to
  1 GB.
- **Phones:** `scripts/phone-test-vault.sh` serves a throwaway demo vault with
  a pairing link.

### Generated files and snapshots

These checked-in files are generated, and tests compare against them. When you
change what they describe, regenerate them and commit the result:

| File | Regenerate with | Checked by |
|---|---|---|
| `crates/jatayu-service/surface.json` (the command surface) and `ui/src/lib/generated/commands.ts` | `make fix`, or `UPDATE_SURFACE=1 cargo test -p jatayu-service --test surface` then `npm --prefix ui run gen:api` | `make test`; `make lint` fails if the client is stale |
| `crates/jatayu-service/mcp.json`, `wire_names.json`, `change_events.json` | `UPDATE_SURFACE=1 cargo test -p jatayu-service` (all four snapshots) | `make test` |
| `crates/jatayu-core/schema/record-schema.json` | `UPDATE_SCHEMA=1 cargo test -p jatayu-core --features schema --test schema` | by hand only; CI runs the UI side, `node ui/scripts/check-types-drift.mjs` |
| `tests/fixtures/schema-golden.json` in the SQLite and Postgres stores | `UPDATE_SCHEMA_GOLDEN=1` (Postgres needs `JATAYU_TEST_DATABASE_URL`) | `make test` |
| `crates/jatayu-vault/tests/fixtures/frozen/` | only for a new record kind: see `tests/fixture_writer.rs` | `make test` |
| `crates/jatayu-core/tests/pinned_strings.rs` | **never**: changing a seal label orphans existing data | `make test` |

Every service command also needs a mock answer in `ui/src/lib/mock*.ts`, or
`ui/scripts/mock-coverage.test.mjs` fails. Bump `PROTOCOL` in
`crates/jatayu-service/src/service.rs` when you remove or narrow a command or
argument, or change a result's shape. Adding a command or an optional argument
does not need a bump.

### Lint and format

```sh
make lint       # cargo fmt --check, clippy -D warnings (workspace and jatayu-app),
                # npm run check, and a check that the generated client is current
make fix        # everything lint can fix itself, and regenerates surface.json and the client
```

`make lint` runs no Rust tests. Rust is formatted with
`use_small_heuristics = "Max"`. The interface uses Prettier (no semicolons,
single quotes, width 100) and ESLint for correctness only.

### CI

| Workflow | When | What |
|---|---|---|
| `check.yml` | every push to `main`, every PR | **Rust:** fmt, clippy, `cargo test` and `cargo test -p jatayu-app` with a Postgres service. **Rust (local models):** fmt, clippy and test of `jatayu-service` with `speech,decisions`. **Interface:** `npm run check`, the browser-extension tests and a package check |
| `audit.yml` | weekly, and when lockfiles change | `cargo audit` and `npm audit --omit=dev` |
| `release.yml` | by hand only | Builds installers and extensions, and optionally a draft or published release |
| `pages.yml` | pushes to `main` touching `site/`, and the `launch-film` release | Publishes `site/` to GitHub Pages |

CI runs on Linux only. macOS and Windows are compiled only by the release
workflow.

### Releasing (maintainers)

Run **Release** from the Actions tab. Its inputs are `platforms` (`all`,
`linux`, `macos`, `windows`), `release` (`none`, which keeps artifacts for 14
days; `draft`; `publish`) and `tag` (default `v<version>`).

The plan job fails unless these agree with the version in
`crates/jatayu-app/tauri.conf.json`:

- `[workspace.package]` in `Cargo.toml` (which also moves `Cargo.lock`) and
  `ui/package.json`;
- in `tauri.conf.json`, `bundle.windows.wix.version` (must start with
  `<version>.`) and Android `versionCode` (must fall in that version's block
  of 1,000);
- `version` and `version_name` in `extensions/browser/manifest.json`;
- `version-name` in the GNOME extension's `metadata.json`.

Bump the iOS and macOS `bundleVersion` in `tauri.conf.json` too. The plan job
checks only that they are numeric, not that they match the version.

Any version that is `0.*` or contains `-` is published as a prerelease. An
asset already on a release is never replaced.

## Contributing

There is no CONTRIBUTING file or PR template yet. Open an issue or a pull
request.

- **Commits.** History is linear: each change lands as one squashed commit.
  The title is a single plain-English sentence in the imperative ("Keep a
  draft being written out of the thread beside it…"), with ` -- ` between the
  gist and the detail, and any body in prose. Don't use `feat:`-style prefixes.
- **Tests come with the change.** Run `make lint` and `make test` before you
  push, and the matching `make test-*` suite when you touch mail, CalDAV,
  Postgres or chat. Regenerate snapshots on purpose (see
  [Generated files and snapshots](#generated-files-and-snapshots)), and add a
  mock answer for every new command.
- **Refactors preserve behaviour.** A refactor may not change any byte written
  to a vault, any wire string (a name sent between client and server, as in
  `wire_names.json`) or export string, any command or tool name, scope or
  effect, or any change event. A snapshot update in a refactor needs a reason
  line by line (see `docs/plans/architecture-refactor.md`).
- **Seal labels never change.** A seal label is the string a record is sealed
  under, such as `jatayu.task.v1:<id>`. Each is pinned in
  `crates/jatayu-core/tests/pinned_strings.rs`, because changing one orphans
  the data already sealed under it.
- **Platform code** goes in a module per platform (`mod.rs` with `linux.rs`,
  `macos.rs` and `windows.rs`), chosen in one place.
- **No personal data** in tests, fixtures, prompts, docs or screenshots. Use
  the fictional persona, Sam Weatherby, an illustrator in Lisbon.
- **Design notes** go in `docs/plans/`: write one for a new feature. Most
  existing notes say "Delivered" and are kept as written, as the reasoning
  behind what was built. Where an older note points at a section of "the
  README", that section is now in [`docs/design.md`](docs/design.md).
- **Third-party notices.** `THIRD-PARTY-NOTICES.md` is maintained by hand. Add
  an entry when you ship a new dependency, model or font.

## Project layout

The workspace has 18 crates, layered from bottom to top:
`core` → `store-sql` → `store-sqlite` / `store-postgres` → `vault` →
`service` → `chat` / `server` → `cli` / `app`.

| Crate | Role |
|---|---|
| `jatayu-core` | Domain model, crypto envelope, storage traits, search. No UI, platform or async runtime |
| `jatayu-store-sql` | The one SQL backend: schema, queries, cascades and the clear/sealed split, shared by both dialects |
| `jatayu-store-sqlite` | The default SQLite driver |
| `jatayu-store-postgres` | The Postgres driver, Supabase included |
| `jatayu-vault` | Wires core to the backends; platform paths; the keychain |
| `jatayu-transfer` | Export and import: Markdown, iCalendar, CSV and OPML, as a zip or a folder |
| `jatayu-mail` | MIME, sanitising, threading, compose, IMAP and SMTP adapters |
| `jatayu-mailindex` | Mail search (tantivy) behind a sealed directory |
| `jatayu-docindex` | Search over the Files folder's documents |
| `jatayu-connect` | MCP client (Streamable HTTP and stdio, OAuth) |
| `jatayu-mcp` | MCP JSON-RPC translation, with no I/O |
| `jatayu-service` | The command surface (`Service::call`, by name, JSON in and out), the assistant, scheduler, feeds and mail sync. Features `speech`, `decisions` |
| `jatayu-chat` | The Matrix bot, relay and MatrixRTC calls |
| `jatayu-server` | Serving a vault: TLS, local socket, pairing, MCP, web access, multi-user |
| `jatayu-cli` | The `jatayu` binary |
| `jatayu-focus` | Focused app, idle time and screen lock on Windows, macOS, X11, wlroots and KDE |
| `jatayu-apple-speech` | The speech recogniser and voices macOS and iOS come with, through a small Swift package |
| `jatayu-app` | The Tauri shell: window, tray, media, audio, panel, hotkeys. Not a default member |
| `jatayu-phone` | A Tauri plugin (Kotlin and Swift) for phone usage, the focus guard and health data. Android and iOS only |

| Folder | What is in it |
|---|---|
| `ui/` | The Svelte 5 + TipTap interface. Vite builds four pages (the app, writing help, the corner panel, voice typing). `src/lib/api.ts` is the single boundary to Rust, `src/lib/types.ts` mirrors the Rust types by hand, `src/lib/apps.ts` is the table of apps, `src/lib/mock*.ts` is the mock backend, and tests are in `scripts/*.test.mjs` |
| `extensions/` | The browser extension (plain MV3 JavaScript, no build step; `make extension` packages it) and the GNOME Shell screen-time extension |
| `scripts/` | Setup, dev and test runners; pinned downloads (`vulkan-sdk.sh`, `sherpa-archives.sh`, `appimage-tools.sh`); `desktop-entry.sh`, `android-env.sh`, `phone-test-vault.sh`; the wake-word training pipeline in `wakeword/` |
| `docs/` | [`design.md`](docs/design.md) (the design rationale), [`mobile.md`](docs/mobile.md) (Android and iOS builds) and [`plans/`](docs/plans/), one design note per feature |
| `vendor/` | Two patched crates, each with a CHANGELOG saying why and when it goes: `ruma-identifiers-validation` (security backports) and `sherpa-onnx` (recogniser confidence) |
| `site/` | The project website, published by `pages.yml` |
| `launch/` | The launch film: a storyboard and a Remotion project made from real screens of the mock interface |

### Phones

The Android (8.0 or newer) and iOS (16 or newer) apps are always remote
clients of a computer that holds the vault. They are built from
`crates/jatayu-app` and `ui/` and are not released. Android has been checked
only on the emulator and iOS only in the simulator. For example, for an
Android phone:

```sh
. scripts/android-env.sh
cd crates/jatayu-app
cargo tauri android build --debug --target aarch64 --apk
```

[`docs/mobile.md`](docs/mobile.md) covers SDK setup, iOS, signing and the
phone layout checks.

## Licence

[MIT](LICENSE). The bundled typefaces (Inter and Source Sans 3, both SIL Open
Font License 1.1), the native libraries and the models keep their own
licences. Their texts are in
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
