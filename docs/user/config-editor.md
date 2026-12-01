# Editor Configuration Reference

General editor settings for Token.

---

## Configuration File

| Platform | Path                                 |
| -------- | ------------------------------------ |
| macOS    | `~/.config/token-editor/config.yaml` |
| Linux    | `~/.config/token-editor/config.yaml` |
| Windows  | `%APPDATA%\token-editor\config.yaml` |

---

## Settings

Settings is an opaque preferences page. It uses the theme's panel background
color but ignores that color's transparency; other overlays remain theme-driven.

The page uses the standard themed scrollbar: drag its thumb or click the track
to jump. Scrolling leaves the selected setting unchanged and moves continuously
in pixels, including partially visible rows. Trackpad deltas retain their pixel
distance; keyboard navigation reveals the selected row without snapping the
rest of the page to section boundaries.

Open the separate Settings page with `Cmd+,` (`Ctrl+,` on Windows/Linux) or
the **Open Settings** command. Categories appear in the left navigation, with
compact category buttons in small windows. Search filters the selected category.
Use Up/Down to select a row, Left/Right to cycle presets, or click a checkbox or
preset control. Clicking the row label only selects it.
Preset changes save immediately; Escape closes the page without undoing them. The Theme
row opens the existing theme picker.

**Appearance** groups the theme, editor chrome, and status-bar font.
**Editor** groups editing assistance and indentation. **Files & Session**
contains line endings, automatic saving, external-change reloading, and session
restore/save preferences. **All Settings** follows the same category order;
selecting a category exposes its smaller groups.

Tab/Shift+Tab cycles categories, including [Keymap](config-keymap.md#editing-in-settings),
or moves between controls while a configuration form is open.
The Keymap category records shortcuts with an explicit Save/Cancel step; its base-preset
chips save immediately. General controls and keymap overrides use separate files.

The file accepts values outside the offered presets. Such values show no active
chip and stay unchanged until you choose a preset. Saves preserve unknown YAML
keys, but not comments or formatting. That includes keys for features Token no
longer has (`completion:`, `hover_on_mouse`, `hover_delay_ms`, `lsp.inlay_hints`):
they are ignored and left in the file.

The **Language servers** category includes a master switch and a list of editable
servers, plus **+ Add** for custom executables, languages, arguments and root
markers. The master switch applies immediately; each record's enabled checkbox
is applied with **Save**.
A server's switch retains its own preference when the
master switch is Off. Selecting an unchanged choice does not save again.

Executable rows show the saved command. Presets become ordinary editable records
when configuration is initialized or migrated. Their
list entries open an adjacent draft editor for paths, arguments and advanced
JSON/YAML options, with Browse, executable lookup, live status and Open log.
Save saves that server and rebinds documents affected by its language
assignments; Cancel/Escape discards only
unapplied edits. Validation or save failures keep the draft and leave the live
configuration unchanged. Live process-state rows remain read-only. Status updates without
reopening Settings. The existing Language Servers picker remains available.

See [Language servers](language-servers.md) for setup, supported executables,
server-specific settings, and troubleshooting.

Go files use `gopls` from your `PATH`. No configuration is needed when it is
installed; to override its location, set `lsp.servers.gopls.command` in the
config file. Go projects use the open workspace root, falling back to the
nearest `go.work` or `go.mod` when opening a file outside a workspace.

### Formatting

**Settings → Formatting** configures an external formatter for each language.
Select an entry to edit its language, enabled switch, executable (including Browse),
and arguments. **+ Add** creates a draft; **Save** applies it, **Cancel** discards
unapplied changes, and **Remove** deletes the entry. Each language can have one
command formatter. Install formatter executables separately.

Format Document and both format-on-save options prefer an enabled command over LSP,
even when language servers are disabled. Disabled or absent entries use LSP instead.
Format Selection continues to use LSP range formatting; command formatters process
whole documents only.

Python defaults to Ruff:

```yaml
formatters:
  python:
    enabled: true
    command: ruff
    args: [format, --stdin-filename, "{file}", --quiet, "-"]
format_on_save: false
auto_save:
  format_on_save: false
```

Arguments are a JSON/YAML list of strings, not a shell command. `{file}` expands
inside arguments to the absolute document filename (the destination for Save As).
The formatter receives the current buffer, including unsaved edits, on stdin and
must return the complete formatted UTF-8 document on stdout. Commands should not
modify files in place. Token runs the executable directly, without shell expansion,
from the file's parent directory. Untitled buffers use a synthetic filename for
their language in the workspace, or the application's working directory.

Ruff discovers project configuration using the filename and working directory.
Customize its behavior in `pyproject.toml` or Ruff's configuration files, or change
the command/arguments to another stdin/stdout formatter.

Formatting is undoable in one step. A missing executable, nonzero exit, invalid
UTF-8, excessive output, or five-second command timeout leaves the buffer unchanged
and reports an error. Token does not fall back to LSP after a configured command
fails. Saves continue unformatted with a warning. Results for changed or closed
buffers cannot overwrite newer edits.

An omitted `formatters` field seeds Python's Ruff default. An explicitly saved map
is authoritative: `formatters: {}` removes all external formatters, and removed
entries stay removed after reloading.

### Auto-save

Auto-save is off by default. The **Files & Session → Saving** group offers focus-loss, idle,
and combined modes, along with delay presets. **Formatting** has the independent
**Format on auto-save** switch:

```yaml
auto_save:
  mode: after_delay
  delay_ms: 1000
  format_on_save: false
```

Modes are `off`, `on_focus_loss`, `after_delay`, and `on_focus_loss_and_delay`.
Idle means time since the last edit in each file, including background tabs.
Cursor movement and scrolling do not reset it. Focus loss means leaving the
native window, not switching tabs or panes. Custom YAML delays are preserved;
their effective range is 100 ms through 24 hours.

Auto-save writes modified files with a path, including new named files. It skips
untitled and image/binary documents, known external conflicts, and pending file
operations. CSV saving waits until every pane's cell draft has been committed or
cancelled; losing focus never commits the draft. Automatic formatting is separate
from the manual `format_on_save` setting.

Write failures preserve unsaved contents and show `!` in the tab plus **Save
failed** in the status bar. They do not repeatedly retry the same revision;
new edits or a successful manual save allow saving again. The writer retains
its external-change checks. Auto-save does not recover untitled text and is not
crash recovery.

### Closing unsaved files

Closing an unsaved tab, split group or window asks to **Save**, **Discard Changes**
or **Cancel**. Multiple affected documents offer Save All and Discard All Changes.
Save waits for the disk write to succeed; untitled documents open Save As one at a
time. Cancelling a dialog or a failed write keeps the tabs open. Ordinary Save
also opens Save As for an untitled document.

Closing one view of a document does not prompt if another view keeps its edits.
Uncommitted CSV cell text belongs to its pane and is protected separately: Save
commits it before writing. Conflicting edits to the same cell in two views, or a
cell removed from the source, stop closing and retain the drafts for review.
This confirmation is independent of auto-save; it is not crash recovery.

### Session restore

The **Files & Session → Session** group controls two independent options, both enabled by default:

```yaml
session:
  restore: true
  save_on_exit: true
```

Token remembers saved-file tabs, split direction/ratios, the active tab in each
pane, the focused pane, selections/multiple cursors, soft wrapping and scroll
positions. CSV tabs retain their grid mode and selected cell, not an unfinished
cell edit. Each workspace has its own session; windows without a workspace use
the default session. Moving a workspace creates a new session identity.

`--new` (`-n`) starts empty without restoring. Otherwise explicit command-line
files open after the session and the first successfully opened argument takes
focus; an explicit line/column takes precedence over the saved cursor.
`--new` does not disable saving the new session on exit.

Session JSON lives in `sessions/` beside `config.yaml`: `default.json` for
non-workspace windows and a stable workspace-path hash for each workspace.
Writes atomically replace the previous metadata after queued file saves finish.
Multiple windows for the same workspace share that file; the last window to exit
wins. There is no periodic crash snapshot or session history.

Restoration reads current file contents from disk, skips missing/unreadable files,
collapses empty panes and clamps positions to changed files. Unsaved text and undo
history are **not** recovered. Untitled tabs, terminal sessions, preview panes,
sidebar expansion and window geometry are not persisted by this feature.

Malformed, unsupported or oversized metadata is left untouched rather than
overwritten on exit. Restore/save failures are logged; restore failures also
appear in the status bar. Move the affected JSON file out of `sessions/` to start
saving a fresh session. Metadata is limited to 4 MiB, 512 tabs, 128 panes and
4,096 selections per tab.

### File Explorer navigation

**Settings → Files & Session → File Explorer → Reveal active file** controls
whether navigating to a file expands its parent folders, selects it, and scrolls
it into view. This is enabled by default; set `explorer_auto_reveal: false` in
`config.yaml` to disable it.

Automatic reveal keeps keyboard focus where it is and leaves a hidden explorer
closed. Manual tree selection and scrolling remain in place until you navigate
to another file or editor pane. Files outside the workspace and untitled tabs
leave the tree selection unchanged. The explicit **Reveal Active File** command
still opens and focuses the explorer when automatic reveal is disabled.

### External file changes

`auto_reload: true` (the default) reloads open, unmodified text files when they
change outside Token. Turn off **Files & Session → Reload external changes** to ask before
reloading even clean buffers. Checks run on filesystem notifications and window
refocus, including files outside the workspace and ignored files.

Unsaved edits are never silently replaced. A `!` in the tab title indicates an
unresolved outside change or deletion. The dialog defaults to **Keep Editing**;
**Reload from Disk** discards local edits, while **Overwrite Disk with My Version**
requires the disk still to match the version the dialog detected. Deleted files
offer **Recreate File with My Version** instead. **Save My Version As…** saves to
another destination through the normal native dialog. Save or the **Resolve
External File Change** command reopens a deferred conflict.

CSV grids retain their mode on reload. Finish or cancel an active cell edit
before resolving a conflict. Unreadable, binary, or oversized replacements leave
the buffer intact and offer Keep Editing / Save As; text reads retain the normal
50 MiB limit. Image and binary-placeholder tabs do not participate in automatic
text reload. These checks are not an atomic lock against concurrent writers.

### Usages

Run **Find Usages** at a symbol in a named text file to open a persistent Usages
dock panel. It uses the file's language server and groups results by file; it
does not scan the workspace itself. **Show Usages** keeps the transient popup
behavior. Starting either action supersedes the pending references search.

In the panel, use Up/Down or Page Up/Page Down to select rows, Left/Right to
collapse/expand a file, and Enter to toggle a file or open a location. A single
click selects, a double click opens, and a file's chevron toggles its group.
The mouse wheel scrolls; Escape returns focus to the editor. Results remain
available after navigation or closing the dock; **View: Toggle Usages** reopens
it without rerunning the search.

Results are a snapshot, not a live index. Run Find Usages again after edits.
Changing or closing the source while a search is pending cancels that search;
moving the caret, changing focus or closing the panel does not. Late responses
never reopen the panel or steal focus. Loading, empty results, unavailable
servers, timeouts and the 200-location result limit are shown in the panel.
Previews use unsaved open buffers when available; bounded background reads may
leave other previews blank without preventing navigation.

### `theme`

The active theme ID.

- **Type:** `string`
- **Default:** `"default-dark"`
- **Example:** `theme: "fleet-dark"`

See [config-theme.md](config-theme.md) for available themes and customization.

### `editor_font` and `ui_font`

Font families are configured independently in `config.yaml`:

```yaml
editor_font: "JetBrains Mono"
ui_font: "Inter"
```

These defaults are bundled; no font installation or runtime download is needed.
`editor_font` controls code, terminal grids, file explorer text, tab titles and
all text inputs, including search boxes, Settings search, Find/Replace, symbol
rename and CSV cells. `ui_font` controls non-editable UI text: Settings labels,
menus, buttons and status text. Status-bar size remains
independently configurable with `status_bar_font_size`.

Either setting accepts an installed font-family name. The editor family must
be monospaced. Missing, unreadable or proportional editor fonts fall back to
JetBrains Mono; unavailable UI fonts fall back to Inter. A warning is logged,
and the saved preference is retained. System fonts are discovered in standard
platform font directories; neither setting installs fonts.

Use **Reload Configuration** or restart after editing the file. Font family
selection is currently file-configured, not a font picker in Settings.

### `indent_guides`

Show faint vertical lines at the document's inferred indentation stops. Enabled
by default; toggle **Indent guides** under Settings → Appearance, or set
`indent_guides: false` in `config.yaml`.

Guides follow spaces and expanded tabs, including mixed indentation, and are
clipped to the text viewport. Spacing is inferred from common indentation
increases in a bounded sample of the first 200 lines, falling back to four
columns; tab expansion itself remains four columns. They appear only on the
first visual row of a soft-wrapped line. Whitespace-only lines show their actual indentation; empty
lines do not infer a surrounding scope. CSV, image, binary and terminal views
are unaffected. Set the color through
[`ui.editor.indent_guide`](config-theme.md#editor).

### `cursor_blink_ms`

Cursor blink interval in milliseconds. Set `0` for a steady, non-blinking caret.

- **Type:** `integer`
- **Default:** `600`
- **Example:** `cursor_blink_ms: 500`

### `auto_surround`

Automatically surround selected text when typing an opening bracket or quote character. When enabled, selecting text and typing `(`, `[`, `{`, `"`, `'`, or `` ` `` wraps the selection instead of replacing it (e.g., `hello` → `(hello)`). Works with multi-cursor selections.

- **Type:** `boolean`
- **Default:** `true`
- **Example:** `auto_surround: false`

### `bracket_matching`

Highlight matching brackets when the cursor is adjacent to `(`, `)`, `[`, `]`, `{`, or `}`. Both the bracket under/before the cursor and its matching pair are highlighted with a background color (configurable via the `bracket_match_background` theme color).

- **Type:** `boolean`
- **Default:** `true`
- **Example:** `bracket_matching: false`

---

## Example Configuration

### General settings example

```yaml
# ~/.config/token-editor/config.yaml
theme: "fleet-dark"
cursor_blink_ms: 500
auto_surround: true
bracket_matching: true
```

## Per-file text settings

See [EditorConfig and text settings](editorconfig.md) for project rules, user
defaults, line-ending handling, and undoable save cleanup.

### Tool preset references

Language-server records and per-language formatter records may contain an optional
`preset_id` (for example `ty` or `ruff`). Settings records it when you choose a
bundled preset. It only identifies installation guidance; it never supplies or
overrides execution settings. You can rename the record, edit its command and
arguments, or retain an unknown preset ID without changing this behavior. Custom
records omit this field. Available presets and default configurations are separate:
adding a new preset to Token does not add it to your saved configuration.
