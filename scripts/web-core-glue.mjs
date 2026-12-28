// The page's part of an own core that draws with WebGPU (third word "gpu" in
// scripts/own-cores.txt): wasm-bindgen makes the JavaScript that the core calls. Writes
// <stem>.wasm and <stem>.js into the output folder.
// Usage: node scripts/web-core-glue.mjs <built .wasm> <output folder>
// Needs wasm-bindgen in the version of the crate: the copy that wasm-pack has fetched for
// scripts/build-web-wasm.*, or `cargo install wasm-bindgen-cli --version <version> --locked`.
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readdirSync, readFileSync, renameSync, rmSync } from "node:fs";
import { homedir } from "node:os";
import { basename, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const repo = join(dirname(fileURLToPath(import.meta.url)), "..");
const [built, output] = process.argv.slice(2);
if (!built || !output) throw new Error("usage: web-core-glue.mjs <built .wasm> <output folder>");

const lock = readFileSync(join(repo, "Cargo.lock"), "utf8");
const version = /name = "wasm-bindgen"\r?\nversion = "([^"]+)"/.exec(lock)?.[1];
if (!version) throw new Error("Cargo.lock has no wasm-bindgen");

/** wasm-pack's folder of helpers. */
function cache() {
  if (process.env.WASM_PACK_CACHE) return process.env.WASM_PACK_CACHE;
  const local = { darwin: join(homedir(), "Library", "Caches"), win32: process.env.LOCALAPPDATA ?? "" }[process.platform];
  return join(local ?? process.env.XDG_CACHE_HOME ?? join(homedir(), ".cache"), ".wasm-pack");
}

function wasmBindgen() {
  const program = process.platform === "win32" ? "wasm-bindgen.exe" : "wasm-bindgen";
  const kept = existsSync(cache()) ? readdirSync(cache()).filter((name) => name.startsWith("wasm-bindgen")) : [];
  const places = ["wasm-bindgen", ...kept.map((name) => join(cache(), name, program))];
  const fits = (place) => spawnSync(place, ["--version"], { encoding: "utf8" }).stdout?.trim() === `wasm-bindgen ${version}`;
  const found = places.find(fits);
  if (!found) throw new Error(`wasm-bindgen ${version} not found: cargo install wasm-bindgen-cli --version ${version} --locked`);
  return found;
}

const stem = basename(built, ".wasm");
const folder = mkdtempSync(join(output, ".glue-"));
try {
  // The core puts translated code into its table of functions: that export must stay.
  const args = ["--target", "bundler", "--no-typescript", "--keep-lld-exports", "--out-dir", folder, built];
  const result = spawnSync(wasmBindgen(), args, { stdio: "inherit" });
  if (result.status !== 0) throw new Error(`wasm-bindgen failed (${result.status ?? result.error})`);
  for (const kind of ["wasm", "js"]) renameSync(join(folder, `${stem}_bg.${kind}`), join(output, `${stem}.${kind}`));
} finally {
  rmSync(folder, { recursive: true, force: true });
}
