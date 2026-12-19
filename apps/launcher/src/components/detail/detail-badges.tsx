import type { GameDetail } from "../../api/tauri-commands-artwork";
import { useSystems } from "../../hooks/use-system-queries";

const BADGE = "rounded-md px-2.5 py-1 text-xs font-bold phone:px-1.5 phone:py-0.5 phone:text-[10px]";

/** System name + identification state (NO-INTRO VERIFIED / NEEDS REVIEW) + MISSING. */
export function DetailBadges({ game }: { game: GameDetail }) {
  const { data: systems } = useSystems();
  const system = systems?.find((s) => s.id === game.platformId)?.displayName ?? game.platformId;
  return (
    <div className="flex flex-wrap gap-2 phone:gap-1">
      <span className={`${BADGE} bg-[#2A2A35] text-[#DAD5FF]`}>{system.toUpperCase()}</span>
      {game.datName !== null ? (
        <span className={`${BADGE} bg-[#2A2A35] text-text-soft`}>NO-INTRO VERIFIED</span>
      ) : (
        <span className={`${BADGE} bg-warning text-[#1A1406]`}>NEEDS REVIEW</span>
      )}
      {game.missing && <span className={`${BADGE} bg-[#2A2A35] text-white`}>MISSING</span>}
    </div>
  );
}
