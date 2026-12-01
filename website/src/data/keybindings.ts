// The Keybindings page's data. Bindings, bindable commands and conditions come
// from keybindings.generated.json, which scripts/gen-keybindings.ts builds from
// the editor's keymap.yaml and sources. Only presentation lives here: which
// category a keymap section is shown under, and key symbols.

import generated from "./keybindings.generated.json";

export interface Keybinding {
  action: string;
  /** Display form, e.g. "⌘⇧S". Empty for a command with no default key. */
  keys: string;
  /** The exact `key` string from keymap.yaml, e.g. "cmd+shift+s". */
  key: string;
  command: string;
  when?: string[];
  platform?: string;
  notes?: string;
}

export interface KeybindingCategory {
  id: string;
  label: string;
  items: Keybinding[];
}

interface GeneratedBinding {
  key: string;
  command: string;
  when?: string[];
  platform?: string;
}

/** keymap.yaml section -> category on the page. Unlisted sections keep their own name. */
const SECTION_CATEGORY: Record<string, string> = {
  General: "Files",
  "File Operations": "Files",
  "Undo/Redo": "Editing",
  Clipboard: "Editing",
  Editing: "Editing",
  Selection: "Selection",
  "Selection Navigation": "Selection",
  "Expand/Shrink Selection": "Selection",
  Escape: "Selection",
  "Basic Navigation": "Cursor",
  "Modals/Dialogs": "Search",
  "Panels/Docks": "Panels",
  Workspace: "Panels",
  "Context menu": "Panels",
  "Layout: Splits": "Layout",
  "Layout: Tabs": "Layout",
  "Layout: Focus Groups": "Layout",
  "Markdown Preview": "View",
  "Image Viewer": "View",
  "Go to Definition + Jump History": "Code",
  "Rename and formatting": "Code",
  "Show Usages / Find Usages": "Code",
};

const CATEGORY_ORDER = [
  "Files",
  "Editing",
  "Selection",
  "Cursor",
  "Search",
  "Code",
  "Layout",
  "Panels",
  "View",
];

const KEY_SYMBOLS: Record<string, string> = {
  cmd: "⌘",
  meta: "⌘",
  ctrl: "⌃",
  alt: "⌥",
  shift: "⇧",
  enter: "↩",
  escape: "⎋",
  tab: "⇥",
  backspace: "⌫",
  delete: "⌦",
  space: "Space",
  up: "↑",
  down: "↓",
  left: "←",
  right: "→",
  home: "Home",
  end: "End",
  pageup: "Page Up",
  pagedown: "Page Down",
  insert: "Insert",
  plus: "+",
  numpad_add: "Num +",
  numpad_subtract: "Num −",
};

const MODIFIER_ORDER = ["ctrl", "alt", "shift", "cmd", "meta"];

/** "cmd+shift+s" -> "⌘⇧S"; chord strokes are separated by a space. */
export function displayKeys(key: string): string {
  return key
    .split(" ")
    .map((stroke) => {
      const parts = stroke.split("+");
      const name = parts.pop() ?? "";
      const modifiers = parts
        .sort((a, b) => MODIFIER_ORDER.indexOf(a) - MODIFIER_ORDER.indexOf(b))
        .map((part) => KEY_SYMBOLS[part] ?? part)
        .join("");
      const numpad = name.match(/^numpad(\d)$/);
      const label = numpad
        ? `Num ${numpad[1]}`
        : (KEY_SYMBOLS[name] ?? (name.length === 1 ? name.toUpperCase() : name.toUpperCase()));
      // Word-like key names need a gap after the modifier symbols.
      return modifiers && label.length > 1 && !/^F\d+$/.test(label) ? `${modifiers} ${label}` : modifiers + label;
    })
    .join(" ");
}

const labels = generated.labels as Record<string, string>;

/** Names for commands whose identifier does not describe what the key does. */
const ACTION_OVERRIDES: Record<string, string> = {
  EscapeSmartClear: "Collapse Cursors, Then Clear Selection",
  CollapseToSingleCursor: "Collapse to Single Cursor",
};

/** The command palette's name where it has one, else the command name spelled out. */
function actionName(command: string): string {
  if (command in ACTION_OVERRIDES) return ACTION_OVERRIDES[command];
  const label = labels[command];
  if (label) return label.replace(/\.\.\.$/, "");
  return command
    .replace(/^MoveCursor/, "Move ")
    .replace(/WithSelection$/, ", Extending Selection")
    .replace(/([a-z0-9])([A-Z])/g, "$1 $2")
    .replace(/\s+,/g, ",")
    .replace(/\s+/g, " ")
    .trim();
}

function toItem(binding: GeneratedBinding): Keybinding {
  return {
    action: actionName(binding.command),
    keys: displayKeys(binding.key),
    key: binding.key,
    command: binding.command,
    when: binding.when,
    platform: binding.platform,
    notes: binding.platform === "macos" ? "macOS only" : undefined,
  };
}

const slug = (label: string) => label.toLowerCase().replace(/[^a-z0-9]+/g, "-");

const grouped = new Map<string, Keybinding[]>();
for (const section of generated.sections as { label: string; items: GeneratedBinding[] }[]) {
  for (const binding of section.items) {
    // The macOS-only Cmd+Arrow aliases belong with the commands they alias.
    const category = section.label.startsWith("macOS-specific")
      ? binding.command.endsWith("WithSelection")
        ? "Selection"
        : "Cursor"
      : (SECTION_CATEGORY[section.label] ?? section.label);
    const items = grouped.get(category) ?? [];
    items.push(toItem(binding));
    grouped.set(category, items);
  }
}

const ordered = [
  ...CATEGORY_ORDER.filter((label) => grouped.has(label)),
  ...[...grouped.keys()].filter((label) => !CATEGORY_ORDER.includes(label)),
];

/** Every default binding, in keymap.yaml order within each category. */
export const keybindings: KeybindingCategory[] = ordered.map((label) => ({
  id: slug(label),
  label,
  items: grouped.get(label) ?? [],
}));

/** Bindable commands that ship without a key. */
export const unboundCommands: Keybinding[] = (generated.unbound as string[]).map((command) => ({
  action: actionName(command),
  keys: "",
  key: "",
  command,
}));

/** Every condition a binding's `when` list accepts. */
export const conditions = generated.conditions as { name: string; doc: string }[];

/** Mouse gestures are not keymap entries; they are listed for completeness. */
export const mouseGestures = [
  { action: "Add or Remove a Cursor", keys: "⌥ Click" },
];
