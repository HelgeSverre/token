# Token - A Multi-Cursor Text Editor

**Multi-cursor, code editor inspired by JetBrains IDEs, Vibe-coded in Rust, using Amp Code.**
<br>
The repository includes a reviewed archive of 171 Amp conversations that informed
the project.

![Rust](https://img.shields.io/badge/Rust-000000.svg?logo=rust&logoColor=white&style=flat)
[![Amp](https://img.shields.io/badge/Amp%20Code-191C19.svg?logo=data:image/svg%2bxml;base64,PHN2ZyB3aWR0aD0iMjEiIGhlaWdodD0iMjEiIHZpZXdCb3g9IjAgMCAyMSAyMSIgZmlsbD0ibm9uZSIgeG1sbnM9Imh0dHA6Ly93d3cudzMub3JnLzIwMDAvc3ZnIj4KPHBhdGggZD0iTTMuNzY4NzkgMTguMzAxNUw4LjQ5ODM5IDEzLjUwNUwxMC4yMTk2IDIwLjAzOTlMMTIuNzIgMTkuMzU2MUwxMC4yMjg4IDkuODY3NDlMMC44OTA4NzYgNy4zMzg0NEwwLjIyNTk0IDkuODkzMzFMNi42NTEzNCAxMS42Mzg4TDEuOTQxMzggMTYuNDI4MkwzLjc2ODc5IDE4LjMwMTVaIiBmaWxsPSIjRjM0RTNGIi8+CjxwYXRoIGQ9Ik0xNy40MDc0IDEyLjc0MTRMMTkuOTA3OCAxMi4wNTc1TDE3LjQxNjcgMi41Njg5N0w4LjA3ODczIDAuMDM5OTI0Nkw3LjQxMzggMi41OTQ4TDE1LjI5OTIgNC43MzY4NUwxNy40MDc0IDEyLjc0MTRaIiBmaWxsPSIjRjM0RTNGIi8+CjxwYXRoIGQ9Ik0xMy44MTg0IDE2LjM4ODNMMTYuMzE4OCAxNS43MDQ0TDEzLjgyNzYgNi4yMTU4OEw0LjQ4OTcxIDMuNjg2ODNMMy44MjQ3NyA2LjI0MTcxTDExLjcxMDEgOC4zODM3NkwxMy44MTg0IDE2LjM4ODNaIiBmaWxsPSIjRjM0RTNGIi8+Cjwvc3ZnPg==&style=flat)](docs/ampcode-threads/README.md)
![License: MIT](https://img.shields.io/badge/License-MIT-007ACC.svg?style=flat)
[![token-editor.com](https://img.shields.io/badge/🌐_token--editor.com-007ACC?style=flat)](https://token-editor.com)

<img src="assets/screenshot-v2-pretty.png" alt="Token Screenshot" />

---

## Installation

### Pre-built Binaries

Download the latest release for your platform from [token-editor.com](https://token-editor.com#install)
or [GitHub Releases](https://github.com/HelgeSverre/token/releases).

### Building from Source

Requires the [Rust toolchain](https://rustup.rs/).

```bash
git clone https://github.com/HelgeSverre/token
cd token
just setup    # Install dependencies
just release  # Build optimized binary
just run      # Run the editor
```

For development:

```bash
just dev      # Run debug build (faster compile)
just watch    # Start bacon watch mode
```

Windows MSI packaging requires Windows, the Rust MSVC toolchain, PowerShell 7,
and WiX Toolset 3.14 (`candle.exe`/`light.exe` on PATH, or the installation directory
in `WIX`). Run `just bundle-windows`; the installer is written to
`target/x86_64-pc-windows-msvc/release/bundle/msi/Token.msi`. The CI-only smoke script
installs and uninstalls the package, so run it only on a disposable Windows system.

---

## Quick Start

1. **Open a file**: `token path/to/file.rs` or use Cmd+O
2. **Open a folder**: `token path/to/project/` or use Cmd+Shift+O
3. **Command palette**: Cmd+Shift+A for all available commands
4. **Toggle sidebar**: Cmd+1 to show/hide the file tree

### Command line

`token` returns to the shell right away and opens files in the editor that
is already running; a folder always gets its own window.

| Invocation                    | Effect                                                            |
| ----------------------------- | ----------------------------------------------------------------- |
| `token src/main.rs:42:7`      | Open at line 42, column 7 (`--line`/`--column` also work)         |
| `token -w notes.md`           | Block until the tab is closed (or the editor exits)               |
| `token -w`                    | Block until the editor exits                                      |
| `token .`                     | Open the folder in its own window, reusing one already showing it |
| `echo text \| token -`        | Open stdin in a new tab                                           |
| `token --new-window file.rs`  | Start a separate editor with only that file, outside the session  |
| `token --read-only file.rs`   | Open the file read-only                                           |
| `token --single-file file.rs` | Open one file in its own minimal window                           |
| `token --foreground file.rs`  | Run the editor in this process, logs on stderr                    |
| `token automate instances`    | List running editors; `--instance <pid>` targets one              |

`--read-only` refuses edits and Save for the files it names; navigation,
search, copy and Save As still work, and the file still reloads when it changes
on disk. **Toggle Read-Only** in the command palette switches a document either
way. A file that is already open with unsaved changes stays editable.

`--single-file` takes exactly one file and gives it a window of its own: no
session is restored or saved, the tab bar and panels start hidden, and closing
the file quits. Nothing is disabled. Panels open with their usual shortcuts, and
the tab bar appears when a second file opens (for example through Go to
Definition). Later `token file` calls never land in such a window. The two flags
combine: `token --single-file --read-only file` is a viewer, and
`token --single-file file` a one-off editor, which suits a file manager's View
and Edit actions.

Use it as a blocking editor with `git config --global core.editor "token -w"`
or `export EDITOR="token -w"`.

### Shell completions

`token --completions <shell>` prints a completion script for bash, zsh, fish,
powershell or nu:

```bash
token --completions zsh > "${fpath[1]}/_token"
token --completions bash > /etc/bash_completion.d/token
token --completions fish > ~/.config/fish/completions/token.fish
token --completions powershell >> $PROFILE
token --completions nu | save ~/.config/nushell/completions/token.nu   # then `source` it in config.nu
```

---

## Keyboard Shortcuts

Common shortcuts (Cmd = Command on macOS, Ctrl on Windows/Linux):

### Files & Navigation

| Action          | Shortcut    |
| --------------- | ----------- |
| Save            | Cmd+S       |
| Open File       | Cmd+O       |
| Open Folder     | Cmd+Shift+O |
| Command Palette | Cmd+Shift+A |
| Go to Line      | Cmd+L       |
| Find/Replace    | Cmd+F       |
| Toggle Sidebar  | Cmd+1       |

### Editing

| Action         | Shortcut      |
| -------------- | ------------- |
| Undo           | Cmd+Z         |
| Redo           | Cmd+Shift+Z   |
| Copy/Cut/Paste | Cmd+C/X/V     |
| Select All     | Cmd+A         |
| Duplicate      | Cmd+D         |
| Delete Line    | Cmd+Backspace |

### Multi-Cursor

| Action            | Shortcut           |
| ----------------- | ------------------ |
| Add cursor        | Option+Click       |
| Add cursor above  | Option+Option+Up   |
| Add cursor below  | Option+Option+Down |
| Select next match | Cmd+J              |

_Note: Option+Option shortcuts are hardcoded and not remappable via keymap.yaml._

### Navigation

| Action             | Shortcut            |
| ------------------ | ------------------- |
| Word left/right    | Option+←/→          |
| Line start/end     | Cmd+←/→ or Home/End |
| Document start/end | Ctrl+Home/End       |
| Expand selection   | Option+↑            |
| Shrink selection   | Option+↓            |

For the complete keybinding reference, see [docs/KEYBINDINGS.md](docs/KEYBINDINGS.md).

---

## Configuration

Configuration files are stored in `~/.config/token-editor/` on macOS and Linux
and in `%APPDATA%\token-editor\` on Windows:

| File                 | Purpose                                    |
| -------------------- | ------------------------------------------ |
| `keymap.yaml`        | Custom keybindings                         |
| `config.yaml`        | Editor and UI preferences, including fonts |
| `themes/<name>.yaml` | Custom themes                              |

There is no settings page. `Cmd+,` (`Ctrl+,` on Windows/Linux) opens `config.yaml`
and **Open Keymap** opens `keymap.yaml`. Saving either file inside Token applies
it; after an external edit, run **Reload Configuration**. An invalid file is not
applied and its error appears in the status bar.

**Portable mode:** create a `data` directory next to the `token` executable
(`token.exe` on Windows) and every file above, plus recent files, logs and
session state, is kept there instead. Set `TOKEN_CONFIG_DIR` to point at any
other directory; it takes precedence over both locations.

See the documentation for details:

- [Keybindings](docs/KEYBINDINGS.md) — Customize keyboard shortcuts
- [Themes](docs/THEMES.md) — Create and customize themes

---

## Commands

Run `just help` for the full command list.

| Command        | Description                      |
| -------------- | -------------------------------- |
| `just build`   | Build debug binary               |
| `just release` | Build optimized release binary   |
| `just run`     | Run release build                |
| `just dev`     | Run debug build (faster compile) |
| `just test`    | Run all tests                    |
| `just fmt`     | Format code                      |
| `just lint`    | Run clippy lints                 |

The installed command is named `token`; desktop bundles and operating-system
UI use the product name `Token`. On macOS, `just app` detects the host
architecture, builds the native bundle and versioned archive, and opens
`Token.app`.

---

## Built with AI

Token was built primarily through conversations with AI coding assistants, demonstrating effective human-AI
collaboration on complex software projects. The methodology and 171 referenced Amp conversations are preserved in this
repository so the evidence does not depend on a third-party profile remaining public.

- **[Building with AI](docs/BUILDING_WITH_AI.md)** — The framework used to build Token
- **[Amp conversation archive](docs/ampcode-threads/README.md)** — Browse the reviewed transcripts

---

## Documentation

| Document                                              | Description                             |
| ----------------------------------------------------- | --------------------------------------- |
| [KEYBINDINGS.md](docs/KEYBINDINGS.md)                 | Complete keyboard shortcuts reference   |
| [THEMES.md](docs/THEMES.md)                           | Theme customization guide               |
| [BUILDING_WITH_AI.md](docs/BUILDING_WITH_AI.md)       | AI-assisted development framework       |
| [EDITOR_UI_REFERENCE.md](docs/EDITOR_UI_REFERENCE.md) | Technical reference for editor geometry |
| [CHANGELOG.md](docs/CHANGELOG.md)                     | Version history                         |
| [CONTRIBUTING.md](docs/CONTRIBUTING.md)               | Contribution guidelines                 |

---

## License

This project is licensed under the [MIT License](LICENSE.md).

The included font, [JetBrains Mono](assets/JetBrainsMono.ttf), is licensed under the [OFL-1.1](assets/OFL.txt).
The UI font, [Inter 4.1](https://github.com/rsms/inter/releases/tag/v4.1), is bundled unmodified under its [OFL-1.1 license](assets/Inter_OFL.txt).

Markdown preview bundles [Mermaid and Highlight.js](vendor/markdown/README.md)
for offline diagrams and code highlighting, with their MIT and BSD-3-Clause licenses.
