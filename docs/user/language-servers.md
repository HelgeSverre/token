# Language servers

Token uses language servers for diagnostics (squiggles and the Problems panel),
Go to Definition, Show Usages / Find Usages, Rename Symbol, and document or
selection formatting. Completion, hover documentation, signature help, code
actions, inlay hints and workspace symbol search are not part of Token. Language
servers are separate programs installed on your computer; Token starts a matching
server when you open a supported file. Nothing is downloaded automatically.
Syntax highlighting works without a language server.

## Where servers are configured

Servers are records under `lsp.servers` in `config.yaml`. Press Cmd+,
(Ctrl+, on Windows/Linux) to open the file; saving it inside Token applies it.
See [Changing settings](config-editor.md#changing-settings).

Two commands change the switches without editing the file:

- **Toggle LSP** turns all language servers on or off (`lsp.enabled`).
- **Language Servers...** lists every configured server with its live status and
  toggles one server's `enabled` switch.

Status values: **Not started** means no process has started, **Missing** means
its executable could not be found, and **Failed** means startup or repeated
restart failed. **Ready** means the server initialized; project indexing can
still take time. No installer is run automatically.

## Initial server presets

New configurations start with these entries. They are ordinary records in
`config.yaml`, not a separate class of privileged servers or a runtime fallback.

| Files                            | Configuration ID             | Default executable and arguments     | Project markers     |
| -------------------------------- | ---------------------------- | ------------------------------------ | ------------------- |
| Rust                             | `rust-analyzer`              | `rust-analyzer`                      | `Cargo.toml`        |
| Go                               | `gopls`                      | `gopls`                              | `go.work`, `go.mod` |
| JavaScript, TypeScript, JSX, TSX | `typescript-language-server` | `typescript-language-server --stdio` | `package.json`      |
| Python                           | `ty`                         | `ty server`         | `pyproject.toml`    |
| PHP                              | `phpantom`                   | `phpantom_lsp`                       | `composer.json`     |
| Sema                             | `sema`                       | `sema lsp`                           | `sema.toml`         |

Python uses [ty](https://docs.astral.sh/ty/editors/) for language services and
[Ruff](https://docs.astral.sh/ruff/formatter/) for formatting. Install both tools
separately and make them available on PATH, or set their `command` to an absolute
path. Existing saved server catalogs are unchanged. See
[Formatting](config-editor.md#formatting) for command formatter configuration.

For files inside the open workspace, that workspace is the project root. For
other files, Token searches upward for the server's project markers, then falls
back to the file's directory.
Server IDs, not language names, are the keys under `lsp.servers`.

## Add a custom server

Add a record under `lsp.servers`:

1. Choose an unused ID such as `clangd` or `lua-language-server` as the key.
2. Set `command` to the installed executable and `args` to its argument list.
   Token communicates over standard input/output; add a server's stdio argument
   when it requires one.
3. List its `languages` using lowercase registry names.
4. Optionally list `root_markers`, file or directory names such as
   `[compile_commands.json, .git]`. An open workspace takes precedence;
   otherwise the nearest matching ancestor is used, falling back to the file's
   directory.

Only one server is chosen per language. When two enabled records claim the same
language, the alphabetically first server ID wins, and the Language Servers
picker refuses to enable a server whose languages overlap an enabled one.
Adding a record does not add syntax grammars or install server binaries.

YAML for an installed C/C++ server:

```yaml
lsp:
  catalog_version: 1
  servers:
    clangd:
      command: clangd
      args: [--background-index]
      languages: [c, cpp]
      root_markers: [compile_commands.json, .git]
```

YAML language identifiers are lowercase registry names, such as `rust`, `cpp`,
`python`, `typescript`, `tsx`, `lua`, and `markdown`. This complete-catalog example contains only clangd; merge the entry into
your existing `servers` map if you want to keep the other servers.

`catalog_version: 1` marks a complete, authoritative catalog. An empty `servers`
map stays empty. Older configurations without this marker are migrated once:
preset values and the old explicit-routing precedence are materialized into
ordinary records in memory; the marker is written the next time Token saves
the file.

## Configure paths and server options

Configuration lives in `~/.config/token-editor/config.yaml` on macOS/Linux, or
`%APPDATA%\token-editor\config.yaml` on Windows. On macOS/Linux,
`XDG_CONFIG_HOME` overrides the `.config` directory.

For example:

```yaml
lsp:
  catalog_version: 1
  enabled: true
  servers:
    gopls:
      command: /Users/you/go/bin/gopls
      languages: [go]
      args: []
      root_markers: [go.work, go.mod]
    sema:
      command: /Users/you/.cargo/bin/sema
      args: [lsp]
      languages: [sema]
      root_markers: [sema.toml]
    pyright:
      enabled: false
      command: pyright-langserver
      args: [--stdio]
      languages: [python]
      root_markers: [pyproject.toml]
```

`command` is an executable name or path, not a shell command. Put each argument
in the `args` list. Missing argument and root-marker lists are empty in a complete
catalog, so include required arguments such as `--stdio`. Use an absolute path if an app launched from Finder
does not see a program that is available in your terminal.

After saving the file in Token (or running **Reload Configuration** after an
external edit), return to a file of the affected language and run
**Restart Language Server**. Reloading reads the preferences; it does not replace
already-running server processes. After enabling a server, opening or editing a
matching file permits startup. Use **Language Servers...** or **Toggle LSP** to
stop running servers immediately.

Each server also accepts:

- `initialization_options`: JSON-compatible YAML passed as `initializationOptions`
  when its process initializes.
- `settings`: JSON-compatible YAML used to answer `workspace/configuration`.
  Requested section names are dotted paths within this object; missing sections
  return `null`. Include the section wrapper the server requests.

For example, a server asking for `rust-analyzer` reads from
`lsp.servers.rust-analyzer.settings.rust-analyzer`. These options are
server-specific, not universal editor preferences. Consult that server's own
configuration reference and restart it after changing them. The two switch
commands preserve unrelated YAML keys when they save, but not YAML comments or
formatting.

## Troubleshooting

1. Run **Language Servers...** and check the server's switch and status, and
   `lsp.enabled` in `config.yaml`. Installing a server alone does not override a disabled switch.
2. Open the project's directory, not just an unrelated file, and allow indexing
   to finish. Verify the executable runs from your terminal.
3. If it is **Missing**, use an absolute executable path, reload configuration,
   then reopen/edit a matching file. If it is **Failed**, use Restart Language
   Server after correcting its configuration.
4. Use **Open Log File** for startup and protocol errors. Paths and source-related
   diagnostics can appear in logs; review them before sharing.

Configuration files written by earlier versions may contain `completion:`,
`hover_on_mouse`, `hover_delay_ms`, `lsp.inlay_hints` or `preset_id`. Token ignores these
keys and leaves them in the file when it saves.
