// Licence texts of the Rust crates in the web edition or in a phone app: the crates of its main
// package, and after them those of every core of our own (scripts/own-cores.txt) that uses
// others than the parts before. Fails on a licence that about.toml does not accept.
// Windows and macOS do not need this: there cargo-about reads the whole workspace.
// Usage: node scripts/generate-rust-notices.mjs <web | ios | android> <output.txt>  (cargo-about 0.9.2)
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const repo = join(dirname(fileURLToPath(import.meta.url)), "..");
const LAUNCHER = { name: "nostyra-launcher", folder: "apps/launcher/src-tauri" };
const EDITIONS = {
  web: {
    title: "Nostyra Online",
    partOf: "the web edition",
    target: "wasm32-unknown-unknown",
    main: { name: "web-bindings", folder: "crates/web-bindings" },
    others: [{ name: "web-cloud-sync", folder: "crates/web-cloud-sync" }],
    binaries: `The WebAssembly modules of the web edition (nostyra_web_bg.wasm, built from
crates/web-bindings, nostyra_cloud.wasm, built from crates/web-cloud-sync, and Nostyra's own
emulator cores, nostyra_*_libretro.wasm) contain`,
  },
  ios: {
    title: "Nostyra for iOS",
    partOf: "the iOS app",
    target: "aarch64-apple-ios",
    main: LAUNCHER,
    binaries: `The Nostyra iOS app and its own emulator cores (nostyra_*_libretro.framework) contain`,
  },
  android: {
    title: "Nostyra for Android",
    partOf: "the Android app",
    target: "aarch64-linux-android",
    main: LAUNCHER,
    binaries: `The Nostyra Android app and its own emulator cores (libnostyra_nostyra_*.so) contain`,
  },
};
const [id, output] = process.argv.slice(2);
const edition = Object.hasOwn(EDITIONS, id ?? "") ? EDITIONS[id] : undefined;
if (!edition || !output) throw new Error("usage: generate-rust-notices.mjs <web | ios | android> <output.txt>");

function cargo(...args) {
  const result = spawnSync("cargo", args, { cwd: repo, encoding: "utf8", maxBuffer: 1 << 26 });
  if (result.status !== 0) throw new Error(`cargo ${args.join(" ")} failed: ${result.stderr || result.error}`);
  return result.stdout;
}

/** Third-party crates of a package ("name v1.2.3"; our own have their path behind). */
function cratesOf(name) {
  const tree = cargo("tree", "--locked", "-e", "normal", "--prefix", "none", "--target", edition.target, "-p", name);
  const lines = tree.split("\n").map((line) => line.replace(/ \((\*|proc-macro)\)/g, "").trim());
  return lines.filter((line) => /^\S+ v\S+$/.test(line));
}

const list = readFileSync(join(repo, "scripts", "own-cores.txt"), "utf8").split(/\r?\n/);
const words = list.filter((line) => line.trim() && !line.startsWith("#")).map((line) => line.trim().split(/\s+/));
const cores = words.map(([name]) => name);
const listed = new Set();
const packages = [edition.main, ...(edition.others ?? []), ...cores.map((name) => ({ name, folder: `crates/${name}` }))].filter(({ name }) => {
  const crates = cratesOf(name).filter((crate) => !listed.has(crate));
  for (const crate of crates) listed.add(crate);
  return crates.length > 0;
});

const temp = mkdtempSync(join(tmpdir(), "nostyra-notices-"));
try {
  const parts = packages.map(({ name, folder }) => {
    const file = join(temp, `${name}.txt`);
    cargo("about", "generate", "-m", `${folder}/Cargo.toml`, "--target", edition.target, "--locked", "--fail", "-c", "about.toml", "about-parts.hbs", "-o", file);
    const title = `Part of ${edition.partOf}: ${folder}`;
    return `${title}\n${"-".repeat(title.length)}\n${readFileSync(file, "utf8")}`;
  });
  const title = `${edition.title} - third-party Rust crates`;
  const head = `${title}
${"=".repeat(title.length)}

${edition.binaries}
the open-source Rust crates listed below. They are built from their unmodified crates.io
releases (source: https://crates.io/crates/<name>/<version>). Each licence text follows
the list of crates that use it. A core or module has a part of its own here if it
contains crates that the parts before do not name.
`;
  writeFileSync(output, [head, ...parts].join("\n"));
} finally {
  rmSync(temp, { recursive: true, force: true });
}
console.log(`${output}: ${listed.size} crates, parts: ${packages.map(({ name }) => name).join(", ")}`);
