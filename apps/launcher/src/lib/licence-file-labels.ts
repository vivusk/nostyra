const labels = new Map([
  ["LICENSE-Nostyra.txt", "Nostyra (GPL-3.0-or-later + additional permissions)"],
  ["NOTICE.txt", "Core sources and notices"],
  ["THIRD-PARTY-RUST.txt", "Third-party Rust crates"],
  ["THIRD-PARTY-NPM.txt", "Third-party web UI packages"],
  ["LICENSE-libretro-database.txt", "Game database (libretro-database)"],
  ["LICENSE-slang-shaders.txt", "Shaders (slang-shaders)"],
]);

export function licenceFiles(names: string[]) {
  const first = [...labels.keys()];
  return [...first.filter(name => names.includes(name)), ...names.filter(name => !labels.has(name)).sort()]
    .map(name => ({ name, label: labels.get(name) ?? name.replace(/^LICENSE-/, "").slice(0, -4) }));
}
