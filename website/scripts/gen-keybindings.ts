// Regenerates src/data/keybindings.generated.json from the editor's own
// sources, so the Keybindings page cannot drift from what Token ships:
//
//   ../keymap.yaml              every default binding, grouped by its section
//   ../src/keymap/command.rs    every bindable command (for the unbound list)
//   ../src/keymap/context.rs    every `when` condition
//   ../src/commands.rs          the command palette's label for a command
//
// Runs before every build. The output is committed because the hosted build
// has no editor sources; without them this step keeps the committed file.

import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, "../..");
const target = resolve(here, "../src/data/keybindings.generated.json");
const read = (path: string) => readFileSync(resolve(root, path), "utf8");

if (!existsSync(resolve(root, "keymap.yaml"))) {
  if (existsSync(target)) {
    console.log("keymap.yaml not found; keeping the committed keybindings data");
    process.exit(0);
  }
  console.error("keymap.yaml not found and no generated keybindings data exists");
  process.exit(1);
}

interface Binding {
  key: string;
  command: string;
  when?: string[];
  platform?: string;
}

interface Section {
  label: string;
  items: Binding[];
}

// --- keymap.yaml: bindings and the section comments above them -------------

const sections: Section[] = [{ label: "General", items: [] }];
let current: Binding | undefined;
let afterRule = false;
let titled = false;

for (const raw of read("keymap.yaml").split("\n")) {
  const line = raw.trim();
  if (/^# =+$/.test(line)) {
    afterRule = !afterRule;
    titled = false;
    continue;
  }
  if (afterRule && line.startsWith("#")) {
    // Only the first line of a header block names the section.
    if (!titled) {
      // "Panels/Docks (IntelliJ-style Cmd+1/2/7)" -> "Panels/Docks"
      const label = line.replace(/^#\s*/, "").replace(/\s*\(.*\)\s*$/, "");
      sections.push({ label, items: [] });
      titled = true;
    }
    continue;
  }
  const key = line.match(/^- key:\s*"(.*)"\s*(#.*)?$/);
  if (key) {
    current = { key: key[1], command: "" };
    sections[sections.length - 1].items.push(current);
    continue;
  }
  if (!current) continue;
  const command = line.match(/^command:\s*(\w+)/);
  if (command) current.command = command[1];
  const when = line.match(/^when:\s*\[(.*)\]/);
  if (when) current.when = [...when[1].matchAll(/"(\w+)"/g)].map((m) => m[1]);
  const platform = line.match(/^platform:\s*(\w+)/);
  if (platform) current.platform = platform[1];
}

const used = sections.filter((section) => section.items.length > 0);
for (const section of used) {
  for (const item of section.items) {
    if (!item.command) throw new Error(`binding without a command: ${item.key}`);
  }
}

// --- command.rs: every bindable command ------------------------------------

const commandSource = read("src/keymap/command.rs");
const enumStart = commandSource.lastIndexOf("pub enum Command {");
const enumBody = commandSource.slice(enumStart, commandSource.indexOf("\n}", enumStart));
const commands: { name: string; doc: string }[] = [];
let doc: string[] = [];
for (const raw of enumBody.split("\n").slice(1)) {
  const line = raw.trim();
  if (line.startsWith("///")) {
    doc.push(line.replace(/^\/\/\/\s?/, ""));
  } else if (/^[A-Z]\w*,$/.test(line)) {
    commands.push({ name: line.slice(0, -1), doc: doc.join(" ") });
    doc = [];
  } else if (!line.startsWith("#[")) {
    doc = [];
  }
}
if (commands.length < 50) throw new Error("could not read the Command enum");

const bound = new Set(used.flatMap((section) => section.items.map((item) => item.command)));
for (const name of bound) {
  if (!commands.some((command) => command.name === name)) {
    throw new Error(`keymap.yaml binds an unknown command: ${name}`);
  }
}

// --- commands.rs: the palette's label for each bindable command -------------

const labels: Record<string, string> = {};
for (const block of read("src/commands.rs").split("CommandDef {").slice(1)) {
  const action = block.match(/action:\s*Some\(KeymapCommand::(\w+)\)/);
  const label = block.match(/label:\s*"([^"]*)"/);
  if (action && label && !(action[1] in labels)) labels[action[1]] = label[1];
}
const unbound = commands
  .filter((command) => !bound.has(command.name) && command.name !== "Unbound")
  .map((command) => command.name);

// --- context.rs: every `when` condition ------------------------------------

const contextSource = read("src/keymap/context.rs");
const conditionStart = contextSource.indexOf("pub enum Condition {");
const conditionBody = contextSource.slice(conditionStart, contextSource.indexOf("\n}", conditionStart));
const conditions: { name: string; doc: string }[] = [];
doc = [];
for (const raw of conditionBody.split("\n").slice(1)) {
  const line = raw.trim();
  if (line.startsWith("///")) {
    doc.push(line.replace(/^\/\/\/\s?/, ""));
  } else if (/^[A-Z]\w*,$/.test(line)) {
    const snake = line.slice(0, -1).replace(/([a-z0-9])([A-Z])/g, "$1_$2").toLowerCase();
    conditions.push({ name: snake, doc: doc.join(" ").replace(/\s*\(.*?\)/g, "") });
    doc = [];
  }
}

const output = { sections: used, labels, unbound, conditions };
writeFileSync(target, JSON.stringify(output, null, 2) + "\n");
const total = used.reduce((sum, section) => sum + section.items.length, 0);
console.log(
  `${total} bindings in ${used.length} sections, ${unbound.length} commands without a default key, ${conditions.length} conditions`,
);
