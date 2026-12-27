// Runs the core with the web edition's own player code in a worker of a hidden Chrome: with
// translated code and drawn with WebGPU.
//
//   scripts/build-web-cores.sh
//   node crates/nostyra-gamecube/examples/web/browser.mjs <game> [option]...
//
// Milliseconds per field for running and drawing together. Options:
//   state=<file>, fields=60, passes=3, shot=<file.png> of the last picture,
//   press=<field>:<libretro bits in hex>,..., save=<file> for a state at the end,
//   card=<file> in slot A, written back at the end
//   script=<text> as in `controls`, sound=<file> for the samples,
//   slow=<milliseconds>: names the fields that need as long,
//   kept=<file> with the saves of a Wii game, or an empty one, written back at the end
import { spawn } from "node:child_process";
import { createReadStream, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { stripTypeScriptTypes } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
const cores = fileURLToPath(new URL("../../../../apps/launcher/src/player/cores/", import.meta.url));
const chrome = process.env.CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const [game, ...options] = process.argv.slice(2);
const settings = { fields: "60", passes: "3" };
for (const option of options) {
  const at = option.indexOf("=");
  settings[option.slice(0, at)] = option.slice(at + 1);
}
const files = {
  "/": [join(here, "browser.html"), "text/html"],
  "/worker.mjs": [join(here, "browser-worker.mjs"), "text/javascript"],
  "/core.js": [join(cores, "nostyra_gamecube_libretro.js"), "text/javascript"],
  "/core.wasm": [join(cores, "nostyra_gamecube_libretro.wasm"), "application/wasm"],
  "/game": [game, "application/octet-stream"],
};
for (const name of ["core-module.ts", "translated-code.ts", "picture-painter.ts"]) {
  files[`/${name}`] = [join(cores, "..", name), "text/javascript"];
}
if (settings.kept) files["/kept"] = [settings.kept, "application/octet-stream"];
if (settings.card) files["/card"] = [settings.card, "application/octet-stream"];
if (settings.state) files["/state"] = [settings.state, "application/octet-stream"];

const folder = mkdtempSync(join(tmpdir(), "nostyra-gamecube-"));
const server = createServer((request, answer) => {
  if (request.method === "POST") {
    const parts = [];
    request.on("data", (part) => parts.push(part));
    request.on("end", () => {
      answer.end();
      const body = Buffer.concat(parts);
      if (request.url === "/say") console.log(body.toString());
      else if (request.url === "/end") finish(body.length ? body.toString() : null);
      else writeFileSync(settings[request.url.slice(1)], body);
    });
    return;
  }
  if (request.url === "/settings") {
    return answer.end(JSON.stringify({ ...settings, name: game.split("/").at(-1), size: statSync(game).size }));
  }
  const [path, type] = files[request.url] ?? [];
  if (!path) return answer.writeHead(404).end();
  if (path.endsWith(".ts")) {
    const code = stripTypeScriptTypes(readFileSync(path, "utf8"), { mode: "transform" });
    return answer.writeHead(200, { "Content-Type": type }).end(code);
  }
  const range = /bytes=(\d+)-(\d+)/.exec(request.headers.range ?? "");
  if (!range) return answer.writeHead(200, { "Content-Type": type }).end(readFileSync(path));
  answer.writeHead(206, { "Content-Type": type });
  createReadStream(path, { start: Number(range[1]), end: Number(range[2]) }).pipe(answer);
});
server.listen(0, "127.0.0.1", () => {
  const address = `http://127.0.0.1:${server.address().port}/`;
  const flags = ["--headless=new", "--mute-audio", "--no-first-run", "--enable-unsafe-webgpu", `--user-data-dir=${folder}`];
  browser = spawn(chrome, [...flags, address], { stdio: "ignore" });
});
let browser;
const limit = setTimeout(() => finish("no answer in time"), Number(settings.limit ?? 90) * 1000);

function finish(error) {
  clearTimeout(limit);
  if (error) console.error(error);
  browser.once("exit", () => {
    rmSync(folder, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
    process.exit(error ? 1 : 0);
  });
  browser.kill();
}
