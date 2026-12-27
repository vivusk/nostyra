// Runs the core with the web edition's own player code in a worker of a hidden Chrome: with
// translated code and drawn with WebGPU.
//
//   RUSTFLAGS="-C target-feature=+simd128" cargo build --release --lib -p nostyra-ps2 \
//     --target wasm32-unknown-unknown --target-dir target/web-cores
//   mkdir -p target/web-cores/page && node scripts/web-core-glue.mjs \
//     target/web-cores/wasm32-unknown-unknown/release/nostyra_ps2_libretro.wasm target/web-cores/page
//   node crates/nostyra-ps2/examples/web/browser.mjs <game> [option]...
//
// Milliseconds per field for running and drawing together, and memory. Options:
//   state=<file>, fields=200, passes=3, shot=<file.png> of the last picture,
//   from=<field> that the game is at, for press=<field>:<the pad's bits in hex>,... as in
//   the example `states`, save=<file> for a state at the end, sound=<file>,
//   card=<file> in the first slot, cardout=<file> for how it is at the end,
//   real=1 to run fields when the player of the web edition would
import { execFileSync, spawn } from "node:child_process";
import { createReadStream, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { stripTypeScriptTypes } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
const player = fileURLToPath(new URL("../../../../apps/launcher/src/player/", import.meta.url));
const built = fileURLToPath(new URL("../../../../target/web-cores/page/", import.meta.url));
const chrome = process.env.CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const [game, ...options] = process.argv.slice(2);
const settings = { fields: "200", passes: "3" };
for (const option of options) {
  const at = option.indexOf("=");
  settings[option.slice(0, at)] = option.slice(at + 1);
}
const files = {
  "/": [join(here, "browser.html"), "text/html"],
  "/worker.mjs": [join(here, "browser-worker.mjs"), "text/javascript"],
  "/core.js": [join(built, "nostyra_ps2_libretro.js"), "text/javascript"],
  "/core.wasm": [join(built, "nostyra_ps2_libretro.wasm"), "application/wasm"],
  "/game": [game, "application/octet-stream"],
};
for (const name of ["core-module.ts", "translated-code.ts", "picture-painter.ts", "frame-pacer.ts"]) {
  files[`/${name}`] = [join(player, name), "text/javascript"];
}
if (settings.card) files["/card"] = [settings.card, "application/octet-stream"];
if (settings.state) files["/state"] = [settings.state, "application/octet-stream"];

const folder = mkdtempSync(join(tmpdir(), "nostyra-ps2-"));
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
  if (request.url === "/memory") return answer.end(memory());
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

/** What the browser's processes take now, without the pages that they share. */
function memory() {
  const rows = execFileSync("ps", ["-axo", "rss=,command="], { encoding: "utf8" }).split("\n");
  return rows
    .filter((row) => row.includes(folder))
    .map((row) => [parseInt(row, 10) / 1024, /--type=([a-z-]+)/.exec(row)?.[1] ?? "main"])
    .filter(([size, type]) => size > 1 && /renderer|gpu/.test(type))
    .map(([size, type]) => `${type} ${size.toFixed(0)} MB`)
    .join(", ");
}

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
