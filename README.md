<p align="center">
  <img src="assets/icons/sasha-arrows-transparent.png" alt="Sasha" width="96" />
</p>

<h1 align="center">Sasha</h1>
<p align="center">English · <a href="README.zh-CN.md">简体中文</a></p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--only-blue" alt="License: GPL-3.0-only" /></a>
  <img src="https://img.shields.io/badge/Rust-2024_edition-orange" alt="Rust 2024 edition" />
  <img src="https://img.shields.io/badge/platform-Windows-lightgrey" alt="Platform: Windows" />
</p>

Sasha is an open-source serial port debugging tool for the desktop, written in Rust
with GPUI. It combines multiple independent sessions, text and HEX inspection, quick
and timed sending, Lua scripting, live log streaming, and customizable themes in a
compact, native interface.

## Preview

<p align="center">
  <img src="docs/images/sasha-preview.png" alt="Sasha preview: serial port selection and communication settings, and an example terminal session showing received and sent data" width="100%" />
</p>

Original screenshots: [Connect your device](docs/images/sasha-connection.png) · [Inspect and send data](docs/images/sasha-terminal.png)

The project is under active development. Windows is the current development and
validation platform; macOS and Linux builds have not been verified on real hardware.
CI compiles and tests on macOS and Ubuntu, and feedback from macOS and Linux users is
welcome.

## Features

- **Multiple sessions** — independent connections, switched from the right sidebar.
- **Full serial configuration** — port discovery, baud rate, frame format, flow control, DTR/RTS.
- **Receive inspection** — text (with ANSI colors rendered) or HEX, timestamps, search, RX/TX and keyword filters (case, regex, exclude), pause, copy (selection or all), export.
- **Log markers** — right-click an entry to mark it with a name and color; it is highlighted, shown on a mini map beside the scrollbar, and listed in the right dock.
- **Flexible sending** — UTF-8 text or HEX bytes, plus quick-send commands, timed send, and Up/Down recall of previously sent text.
- **Lua scripting** — built-in Lua 5.4 to automate serial workflows; no separate install.
- **Command line** — `sasha-cli` lists ports, sends data, monitors and runs Lua scripts without a window, with exit codes for automation.
- **Live stream output** — append all RX/TX logs of a session to a file in real time.
- **Themes** — Built-in dark and light palettes, including ChatGPT, an in-app color editor, custom TOML themes with live reload, and an optional background image.
- **Updates** — checks GitHub Releases and can install new versions in the app.
- **English and Simplified Chinese** UI.

## Quick start

Build from source (Git and Rust with 2024 edition support; on Windows, the MSVC
toolchain with Visual Studio C++ Build Tools and a Windows SDK):

```powershell
git clone https://github.com/yanggx98/Sasha.git
cd Sasha
cargo run --locked            # or: cargo build --release --locked  ->  target/release/sasha.exe
```

1. Select a detected serial port, or enter its name manually.
2. Set the communication parameters to match your device, then connect.
3. Read incoming data in the log area and type outgoing data in the send field.
4. Press the arrow button to send. Open more sessions from the sidebar.

### Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+T` / `Ctrl+W` | New / close session |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / previous session |
| `Ctrl+1` … `Ctrl+8`, `Ctrl+9` | Jump to session 1–8 / the last session |
| `Alt+1` … `Alt+9` | Send the matching quick-send command |
| `Ctrl+F` | Search logs |
| `Ctrl+Space` | Pause / resume receive display |
| `Ctrl+C` | Copy selected text |

These are the defaults. Everything except copy can be changed in **Settings → Shortcuts**.

## Documentation

- [Usage guide](docs/usage.md) — HEX controls, live stream output, quick send, timed
  send, updates, and the `config.toml` preferences.
- [Themes](docs/themes.md) — built-in and custom themes.
- [Lua scripting API](docs/lua-scripting-api.md)
- [Command line](docs/cli.md) — `sasha-cli` for automation.
- [Contributing](CONTRIBUTING.md)

## Current boundaries

- The visible log history is capped by payload size (**1 MiB** by default, adjustable
  from 4 KiB to 64 MiB in the bottom bar); the oldest entries are dropped past the cap.
  Export saves the visible history in its current display format, not a full raw capture.
- Pausing freezes log display, not the serial connection.
- Real serial connections support one or two stop bits; 1.5 is rejected by the backend.
- Only a Latin monospace font is bundled; other scripts such as Chinese use system fallback fonts. On Linux, install a CJK font (e.g. `fonts-noto-cjk`) if they show as boxes.

## Acknowledgements

Built on [GPUI-KIT](https://github.com/longbridge/gpui-kit) and
[GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui). The bundled monospace
font is [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) (SIL OFL 1.1, see
`assets/fonts/OFL-JetBrainsMono.txt`). AI tools used
during development include DeepSeek, Grok, ChatGPT, Gemini, and Claude.

## Contributing and feedback

Pull requests are welcome; see [CONTRIBUTING.md](CONTRIBUTING.md). Report bugs through
[GitHub Issues](https://github.com/yanggx98/Sasha/issues) with your Windows version,
application revision, reproduction steps, and serial parameters (a screenshot and
display scaling help for UI issues).

## License

Sasha is licensed under the **GNU General Public License v3.0 only
(GPL-3.0-only)**. See [LICENSE](LICENSE) for the full terms.

Dependencies, including GPUI (Apache-2.0), retain their respective licenses.
