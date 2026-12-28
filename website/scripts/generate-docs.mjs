import { readFile, writeFile, mkdir } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { scriptingSources } from "./scripting.mjs";

const root = fileURLToPath(new URL("../../", import.meta.url));
const destination = path.join(root, "website/src/content/docs");
const github = "https://github.com/MesterMan03/Whatever/blob/main/";
const edit = "https://github.com/MesterMan03/Whatever/edit/main/";
const read = (name) => readFile(path.join(root, name), "utf8").then((s) => s.replace(/\r\n/g, "\n"));

const scripting = await scriptingSources(root);
const docRoutes = new Map([
  ["docs/ASSETS.md", "reference/assets/"],
  ["docs/COOKING.md", "reference/cooking/"],
  ["docs/MODDING.md", "reference/modding/"],
  ["docs/PACKING.md", "reference/packing/"],
  ["docs/EDITOR.md", "reference/editor/"],
  ["docs/WEB.md", "reference/web/"],
  ["docs/PROFILING.md", "reference/profiling/"],
  ["docs/PLANAR_REFLECTIONS.md", "reference/planar-reflections/"],
  ["docs/PHYSICS.md", "reference/physics/"],
  ["docs/LIGHTING.md", "reference/lighting/"],
  ["docs/SHADER.md", "reference/shaders/"],
  ["docs/SANDBOX.md", "reference/sandbox/"],
  ["docs/IPC.md", "protocol/specification/"],
  ...Array.from(scripting, ([source, slug]) => [source, `reference/api/${slug}/`]),
]);

function links(markdown, source) {
  return markdown.replace(/\]\(([^\s)]+)\)/g, (all, href) => {
    if (/^(?:[a-z]+:|#|\/)/i.test(href)) return all;
    const [filename, fragment] = href.split("#");
    const resolved = path.posix.normalize(path.posix.join(path.posix.dirname(source), filename));
    const route = docRoutes.get(resolved);
    return route ? `](/${route}${fragment ? `#${fragment}` : ""})` : `](${github}${resolved}${fragment ? `#${fragment}` : ""})`;
  });
}

async function page(route, title, body, source, order) {
  const filename = path.join(destination, `${route}.md`);
  await mkdir(path.dirname(filename), { recursive: true });
  // Sources stay in their original contributor-facing locations; output is ignored.
  const frontmatter = ["---", `title: ${JSON.stringify(title)}`, `editUrl: ${edit}${source}`];
  if (order !== undefined) frontmatter.push(`sidebar: { order: ${order} }`);
  frontmatter.push("---", "", `<!-- Generated from ${source}. Edit the source, then run bun run docs:generate. -->`, "");
  await writeFile(filename, `${frontmatter.join("\n")}${links(body, source).replace(/^# [^\n]+\n/, "")}\n`);
}

let order = 0;
for (const [source, route] of docRoutes) {
  // The packing fixture uses a base64 fence for the native interoperability test.
  const markdown = (await read(source)).replace(/^```base64$/gm, "```text");
  const title = markdown.match(/^# (.+)$/m)?.[1];
  if (!title) throw new Error(`Missing title in ${source}`);
  const position = scripting.has(source) ? ++order : undefined;
  await page(route.replace(/\/$/, ""), title.replaceAll("`", ""), markdown, source, position);
}

// The native enums use named-field and unit variants. Fail on unfamiliar syntax
// rather than silently omitting a new wire message. This is a catalogue generator,
// not a Rust parser or a claim that dynamic subsystem JSON is fully typed here.
function definition(source, kind, name) {
  const start = source.indexOf(`pub ${kind} ${name} {`);
  if (start < 0) throw new Error(`Native IPC definition missing: ${name}`);
  const bodyStart = source.indexOf("{", start);
  let depth = 1;
  let end = bodyStart + 1;
  for (; end < source.length && depth; end++) {
    if (source[end] === "{") depth++;
    else if (source[end] === "}") depth--;
  }
  if (depth) throw new Error(`Unclosed definition: ${name}`);
  return source.slice(bodyStart + 1, end - 1);
}

function wireType(type) {
  const generic = type.match(/^(Option|Vec|Box)<(.+)>$/);
  if (generic) {
    const inner = wireType(generic[2]);
    return generic[1] === "Option" ? `${inner} or null` : generic[1] === "Vec" ? `array of ${inner}` : inner;
  }
  const map = type.match(/^(?:HashMap|BTreeMap)<String, (.+)>$/);
  if (map) return `object mapping strings to ${wireType(map[1])}`;
  const array = type.match(/^\[(.+); (\d+)\]$/);
  if (array) return `array of exactly ${array[2]} ${wireType(array[1])} values`;
  if (type === "String") return "string";
  if (type === "bool") return "boolean";
  if (/^[ui]\d+$/.test(type)) return `${type} integer`;
  if (type === "usize") return "nonnegative native-size integer";
  if (/^f\d+$/.test(type)) return `${type} finite number`;
  if (type === "serde_json::Value" || type === "Value") return "JSON value";
  if (type.endsWith("RuntimeMode")) return '`"client"` or `"server"`';
  return `\`${type.split("::").at(-1)}\``;
}

function fields(body, direction) {
  const output = [];
  let attributes = "";
  for (const line of body.split("\n")) {
    if (line.trim().startsWith("#[")) { attributes += line.trim(); continue; }
    const match = line.match(/^\s*(?:pub )?(\w+): (.+),$/);
    if (!match) continue;
    const [, original, type] = match;
    const name = attributes.match(/rename = "([^"]+)"/)?.[1] || original;
    let requirement = "Required";
    if (attributes.includes("skip_serializing_if")) requirement = "May be omitted";
    else if (attributes.includes("default_recursive")) requirement = "Defaults to true";
    else if (attributes.includes("default")) requirement = type === "String" ? 'Defaults to `""`' : type === "bool" ? "Defaults to false" : "Defaults to empty";
    else if (type.startsWith("Option<")) requirement = direction === "input" ? "May be omitted or null" : "Present; may be null";
    if (attributes.includes("flatten")) {
      output.push("| *(flattened event fields)* | JSON object fields on the message itself | See network event specification; there is no `payload` property | ");
    } else output.push(`| \`${name}\` | ${wireType(type)} | ${requirement} |`);
    attributes = "";
  }
  if (!output.length) throw new Error("Native definition unexpectedly has no fields");
  return `| Field | JSON representation | Presence / default |\n| --- | --- | --- |\n${output.join("\n")}`;
}

const ipc = await read("engine/src/script/ipc.rs");
let catalogue = "These tables are generated from the native Rust definitions at build time. Property names and message tags are literal wire names. Commands execute through the in-process Wasm ABI; see the [internal ABI](/protocol/specification/) for sequencing, validation, dynamic subsystem payloads, and errors.\n\nInteger widths are significant: `u32` is 0–4294967295; `u64` is 0–18446744073709551615; signed integers use their corresponding signed range. JavaScript implementations need an exact-integer strategy for large counters. `f32` and `f64` are finite JSON numbers. A `JSON value` delegates validation to the named subsystem, rather than permitting arbitrary operations.\n";
for (const [name, title, direction] of [
  ["EngineMessage", "Engine → VM deliveries", "output"],
  ["ScriptMessage", "Application commands", "input"],
]) {
  const body = definition(ipc, "enum", name);
  const variantPattern = /^    (\w+)(?: \{\n([\s\S]*?)^    \})?,?$/gm;
  const variants = [...body.matchAll(variantPattern)];
  const residue = body.replace(variantPattern, "").replace(/^\s*\/\/[^\n]*/gm, "").trim();
  if (!variants.length || residue) throw new Error(`Unsupported ${name} syntax; update catalogue generation: ${residue}`);
  catalogue += `\n## ${title}\n\n${variants.length} variants. Native definition: [\`${name}\`](${github}engine/src/script/ipc.rs).\n`;
  for (const [, variant, members] of variants) {
    const payload = members === undefined ? "The type tag is the entire message." : fields(members, direction);
    catalogue += `\n### \`${variant}\`\n\nDiscriminator: \`"type": "${variant}"\`.\n\n${payload}\n`;
  }
}
catalogue += "\n## Shared objects\n\nThese objects appear inside messages; they do not have a `type` discriminator of their own. `TagQuery.includeDisabled` uses camelCase. Engine-emitted optional fields normally serialize as null; `EntityDelta.metadata` and `ModManifestDto.script` can be absent.\n";
for (const [source, names, direction] of [
  ["engine/src/script/ipc.rs", ["ModManifestDto", "LoadOrderDto", "ScriptConfigDto"], "output"],
  ["engine/src/script/ipc.rs", ["CommandNodeSpec", "ArgSpecDto"], "input"],
  ["engine/src/ecs/snapshot.rs", ["SceneDelta", "EntitySnapshot", "EntityMetadata", "EntityDelta"], "output"],
  ["engine/src/scene/document.rs", ["LoadedScene"], "output"],
  ["engine/src/runtime/performance.rs", ["TickTimings", "FrameTimings"], "output"],
]) {
  const text = await read(source);
  for (const name of names) catalogue += `\n### \`${name}\`\n\n[Native definition](${github}${source}).\n\n${fields(definition(text, "struct", name), direction)}\n`;
}
catalogue += "\n### `TagQuery`\n\n```json\n{\"all\":[],\"any\":[],\"none\":[],\"includeDisabled\":false}\n```\n\nAll four fields default to empty arrays / false when omitted; unknown fields are rejected. Tag strings are 1–128 UTF-8 bytes with no control characters. An entity has at most 32 unique tags.\n";
await page("protocol/messages", "Native message catalogue", catalogue, "engine/src/script/ipc.rs");
console.log(`Generated ${docRoutes.size + 1} documentation pages from canonical sources.`);
