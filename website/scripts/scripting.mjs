import { readFile, readdir } from "node:fs/promises";
import path from "node:path";

// Both the site sidebar and Studio follow the links in the Markdown index.
export async function scriptingSources(root) {
  const overview = "docs/SCRIPTING.md";
  const index = await readFile(path.join(root, overview), "utf8");
  const sources = new Map([[overview, "overview"]]);
  const files = await readdir(path.join(root, "docs/scripting"));
  const remaining = new Set(files.filter((file) => file.endsWith(".md")));
  for (const [, slug] of index.matchAll(/\]\(scripting\/([a-z0-9-]+)\.md\)/g)) {
    if (slug === "overview" || !remaining.delete(slug + ".md")) {
      throw new Error(`Invalid or duplicate scripting page in ${overview}: ${slug}`);
    }
    sources.set(`docs/scripting/${slug}.md`, slug);
  }
  if (remaining.size) throw new Error(`Missing links in ${overview}: ${[...remaining].join(", ")}`);
  return sources;
}
