// What there is to sync: the save folder of each game the browser plays, and the cores
// chosen per system.
import { webSystems } from "../catalog/web-systems";
import { dbQuery } from "../db/db-client";
import type { DataDir } from "../fs/data-dir";
import { currentDataDir } from "../fs/data-folder";
import { playsInBrowser } from "../player/own-core-files";
import { entryNameFor } from "../player/web-file-names";
import { splitRomPath } from "../scan/scan-paths";
import { loadWasm } from "../wasm/wasm-module";
import type { UnitRef } from "./cloud-messages";

export interface UnitOfGames {
  unit: UnitRef;
  /** Several when the library has copies of a game: they share the saves. */
  games: number[];
}

type GameRow = { id: number; platform_id: string; sha1: string; rom_path: string };

export const CORE_CHOICES: UnitOfGames = { unit: { kind: "coreChoices" }, games: [] };

/** Units of `gameIds`, or of all visible games. */
export async function gameUnits(gameIds?: number[]): Promise<UnitOfGames[]> {
  const rows = await dbQuery<GameRow>(
    "SELECT id, platform_id, sha1, rom_path FROM games WHERE folder_id IS NOT NULL AND sha1 <> '' ORDER BY id",
  );
  const played = new Set((await webSystems()).filter(playsInBrowser).map((system) => system.id));
  const wanted = rows.filter((row) => played.has(row.platform_id) && (!gameIds || gameIds.includes(row.id)));
  const wasm = await loadWasm();
  const data = await currentDataDir();
  const folders = new Map<string, Promise<string[]>>();
  const units = new Map<string, UnitOfGames>();
  for (const row of wanted) {
    const key = `${row.platform_id}/${row.sha1}`;
    const known = units.get(key);
    if (known) {
      known.games.push(row.id);
      continue;
    }
    const parent = `saves/${row.platform_id}`;
    if (!folders.has(parent)) folders.set(parent, namesIn(data, parent));
    const path = splitRomPath(row.rom_path)?.relative ?? row.rom_path;
    const romFileName = path.slice(path.lastIndexOf("/") + 1);
    const naming = { find: wasm.find_entry_name, create: wasm.new_entry_name };
    const name = entryNameFor((await folders.get(parent)) ?? [], row.sha1, romFileName, "", naming);
    if (!name) continue;
    units.set(key, { unit: { kind: "game", system: row.platform_id, sha1: row.sha1, dir: `${parent}/${name}` }, games: [row.id] });
  }
  return [...units.values()];
}

async function namesIn(data: DataDir, path: string): Promise<string[]> {
  return (await data.list(path)).map((entry) => entry.name);
}
