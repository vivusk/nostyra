const labels = new Map([
  ["LICENSE-Nostyra.txt", "Nostyra (GPL-3.0-or-later + additional permissions)"],
  ["NOTICE.txt", "Core sources and notices"],
]);

export function licenceFiles(names: string[]) {
  const first = [...labels.keys()];
  return [...first.filter(name => names.includes(name)), ...names.filter(name => !labels.has(name)).sort()]
    .map(name => ({ name, label: labels.get(name) ?? name.slice("LICENSE-".length, -4) }));
}
