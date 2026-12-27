/** What a scan says about games whose track files have no .cue. */
export function scanNotesText(games: number): string {
  return games === 1 ? "1 game plays without its music" : `${games} games play without their music`;
}
