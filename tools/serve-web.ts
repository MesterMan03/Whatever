import { existsSync } from "node:fs";
import { join, resolve } from "node:path";
import { webRuntimeFiles } from "./web-files.ts";

const [folder, portText = "8140"] = process.argv.slice(2);
if (!folder) throw Error("Usage: bun run serve:web <web build directory> [port]");
const root = resolve(folder);
const site = existsSync(join(root, "site/index.html")) ? join(root, "site") : root;
const port = Number(portText);
if (!Number.isInteger(port) || port < 1 || port > 65535) throw Error("Invalid port");
const files = new Set<string>([...webRuntimeFiles,"game.bundle","scripts.js","icon.png"]);
for (const name of files) {
  if (!existsSync(join(site, name))) throw Error("Missing web export file " + name);
}
const server = Bun.serve({
  hostname: "127.0.0.1",
  port,
  development: false,
  fetch(request) {
    const { pathname, host } = new URL(request.url);
    const name = pathname === "/" ? "index.html" : pathname.slice(1);
    if (host !== "127.0.0.1:" + port || !files.has(name)) return new Response(null, { status: 404 });
    if (request.method !== "GET" && request.method !== "HEAD") return new Response(null, { status: 405 });
    const file = Bun.file(join(site, name));
    return new Response(file, {
      headers: {
        "Content-Type": name.endsWith(".wasm") ? "application/wasm" : file.type || "application/octet-stream",
        "Cache-Control": "no-store",
        "X-Content-Type-Options": "nosniff",
      },
    });
  },
});
console.log("Serving " + site + " at " + server.url.href);
