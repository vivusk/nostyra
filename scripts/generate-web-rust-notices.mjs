// Licence texts of the Rust crates in the web edition's WebAssembly modules: the crates of
// crates/web-bindings, and after them those of every core (scripts/own-cores.txt) that uses
// others than the parts before. Fails on a licence that about.toml does not accept.
// Usage: node scripts/generate-web-rust-notices.mjs <output.txt>  (cargo-about 0.9.2)
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const repo = join(dirname(fileURLToPath(import.meta.url)), "..");
const [output] = process.argv.slice(2);
if (!output) throw new Error("usage: generate-web-rust-notices.mjs <output.txt>");
const TARGET = "wasm32-unknown-unknown";

function cargo(...args) {
  const result = spawnSync("cargo", args, { cwd: repo, encoding: "utf8", maxBuffer: 1 << 26 });
  if (result.status !== 0) throw new Error(`cargo ${args.join(" ")} failed: ${result.stderr || result.error}`);
  return result.stdout;
}

/** Third-party crates of a package ("name v1.2.3"; our own have their path behind). */
function cratesOf(name) {
  const tree = cargo("tree", "--locked", "-e", "normal", "--prefix", "none", "--target", TARGET, "-p", name);
  const lines = tree.split("\n").map((line) => line.replace(/ \((\*|proc-macro)\)/g, "").trim());
  return lines.filter((line) => /^\S+ v\S+$/.test(line));
}

const list = readFileSync(join(repo, "scripts", "own-cores.txt"), "utf8").split(/\r?\n/);
const cores = list.filter((line) => line.trim() && !line.startsWith("#")).map((line) => line.trim().split(/\s+/)[0]);
const listed = new Set();
const packages = ["web-bindings", ...cores].filter((name) => {
  const crates = cratesOf(name).filter((crate) => !listed.has(crate));
  for (const crate of crates) listed.add(crate);
  return crates.length > 0;
});

const temp = mkdtempSync(join(tmpdir(), "nostyra-notices-"));
try {
  const parts = packages.map((name) => {
    const file = join(temp, `${name}.txt`);
    cargo("about", "generate", "-m", `crates/${name}/Cargo.toml`, "--target", TARGET, "--locked", "--fail", "-c", "about.toml", "about-web.hbs", "-o", file);
    const title = `Part of the web edition: crates/${name}`;
    return `${title}\n${"-".repeat(title.length)}\n${readFileSync(file, "utf8")}`;
  });
  const head = `Nostyra Online - third-party Rust crates
========================================

The WebAssembly modules of the web edition (nostyra_web_bg.wasm, built from
crates/web-bindings, and Nostyra's own emulator cores, nostyra_*_libretro.wasm) contain
the open-source Rust crates listed below. They are built from their unmodified crates.io
releases (source: https://crates.io/crates/<name>/<version>). Each licence text follows
the list of crates that use it. A core has a part of its own here if it contains crates
that the parts before do not name.
`;
  writeFileSync(output, [head, ...parts].join("\n"));
} finally {
  rmSync(temp, { recursive: true, force: true });
}
console.log(`${output}: ${listed.size} crates, parts: ${packages.join(", ")}`);
