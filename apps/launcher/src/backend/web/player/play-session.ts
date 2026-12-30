// One web game session (desktop: the runner process + `finish_session`): opens the
// player, emits `session-started` / `session-launch-timeout` / `session-ended` with
// the desktop payloads, keeps SRAM in sync (every 30 s and when the tab is hidden),
// routes the player's Save / Load buttons through the slot picker, and on exit
// writes the last SRAM, the resume point (`resume.auto_save`) and the play time.
import type { SessionEndedEvent } from "../../../api/tauri-events";
import type { StateSlotId } from "../../../api/tauri-commands-gameplay";
import { emit } from "../web-event-bus";
import { openPlayerFrame, type PlayerFrame } from "./player-frame";
import { keepCoreOption } from "./game-config";
import { playerSavePaths, type FromPlayer, type StartedOwnCore } from "./player-messages";
import { StickSync } from "./memory-stick-sync";
import type { PlayLaunch } from "./play-launch";
import { WEB_EVENTS } from "../../../api/web-commands";
import { recordSession } from "./session-recorder";
import { closeSlotPicker, pickSlot } from "./slot-picker";
import { SramSync } from "./sram-sync";
import { readWebState, writeWebState } from "./web-state-slots";

const FLUSH_INTERVAL_MS = 30_000;
/** No "started" by then: the UI stops showing "Launching…" (desktop event). */
const LAUNCH_TIMEOUT_MS = 60_000;
/** The player did not confirm the exit: close it anyway (SRAM already synced). */
const EXIT_TIMEOUT_MS = 10_000;

type SessionError = NonNullable<SessionEndedEvent["error"]>;

const slotLabel = (slot: StateSlotId) => (slot === "auto" ? "the resume point" : `slot ${slot}`);

/** In-game saves that could be written nowhere. */
function lostSaves(paths: string[]): SessionError {
  const names = paths.map((path) => path.slice(path.lastIndexOf("/") + 1)).join(", ");
  return {
    kind: "core",
    message: "Your last in-game save could not be stored",
    detail:
      `The browser may be out of storage. Not stored: ${names}. The files from before are unchanged.\n` +
      "To make room, delete save states you do not need, or choose a Data folder on this computer in Settings.",
  };
}

export class PlaySession {
  private readonly frame: PlayerFrame;
  private readonly sram: SramSync;
  private readonly stick: StickSync | null;
  private startedAtMs: number | null = null;
  /** What our own core says of itself. */
  private coreVersion = "";
  private exiting = false;
  private finished = false;
  private autoState: { state: Uint8Array; screenshot: Uint8Array | null } | null = null;
  private readonly timers: ReturnType<typeof setTimeout>[] = [];
  private readonly onHidden = () => document.visibilityState === "hidden" && this.frame.send({ type: "flush" });

  constructor(private readonly launch: PlayLaunch, private readonly onEnd: () => void) {
    this.sram = new SramSync(launch.data, launch.savesDir, launch.core.names, launch.facts, launch.loaded, launch.isCardFile);
    this.stick = launch.stick && new StickSync(launch.stick, (text) => this.frame.send({ type: "message", text }));
    this.frame = openPlayerFrame(launch.boot, (message) => void this.onMessage(message));
    this.timers.push(setTimeout(() => this.startedAtMs ?? emit("session-launch-timeout", { gameId: launch.gameId }), LAUNCH_TIMEOUT_MS));
  }

  get gameId(): number {
    return this.launch.gameId;
  }

  /** Exit button: resume point (when on), last SRAM, then the player closes. */
  exit(): void {
    if (this.exiting) return;
    this.exiting = true;
    closeSlotPicker();
    this.frame.send({ type: "exit", autoState: this.launch.autoSave && this.startedAtMs !== null });
    this.timers.push(setTimeout(() => void this.finish(null), EXIT_TIMEOUT_MS));
  }

  private async onMessage(message: FromPlayer): Promise<void> {
    switch (message.type) {
      case "started":
        return this.onStarted(message.data);
      case "sram":
        this.stick?.flush();
        return this.sram.accept(message.data);
      case "kept-files":
        return this.stick?.accept(message.data.files);
      case "save-state-request":
        return this.saveState(message.data.state, message.data.screenshot);
      case "load-state-request":
        return this.loadState();
      case "auto-state":
        this.autoState = message.data;
        return;
      case "error":
        console.error("player:", message.data.message);
        if (message.data.fatal && this.startedAtMs === null) return this.finish(this.startError(message.data.message));
        return;
      case "core-option":
        return this.keepOption(message.data.key, message.data.value);
      case "exited":
        return this.finish(null);
      case "exit-request":
        return this.exit();
    }
  }

  private onStarted(data: { saveFilePath: string } | StartedOwnCore): void {
    this.startedAtMs = Date.now();
    if ("saveFilePath" in data) this.checkSavePath(data.saveFilePath);
    else this.onOwnCoreStarted(data);
    this.timers.push(setInterval(() => this.frame.send({ type: "flush" }), FLUSH_INTERVAL_MS));
    document.addEventListener("visibilitychange", this.onHidden);
    emit("session-started", { gameId: this.gameId });
  }

  /** The bytes of another file would not be this game's save: never write them (phase 00 D4). */
  private checkSavePath(saveFilePath: string): void {
    const { core } = this.launch;
    const expected = core.kind === "ejs" ? `/data/saves/${playerSavePaths(core.saveDir).sram}` : null;
    if (saveFilePath === expected) return;
    console.error(`player saves to ${saveFilePath}, expected ${expected}: SRAM write-back off`);
    this.sram.disable();
    this.frame.send({ type: "message", text: "Saving is off for this session (unexpected save file)." });
  }

  private onOwnCoreStarted({ core, memory, keptFiles }: StartedOwnCore): void {
    this.coreVersion = core.version;
    this.stick?.startFrom(keptFiles);
    const refused = this.sram.startFrom({ sram: memory.battery, rtc: memory.clock, saveFile: memory.saveFile, cards: memory.cards });
    if (refused.length === 0) return;
    const [verb, rest] = refused.length === 1 ? ["cannot be read. It stays as it is", "there"] : ["cannot be read. They stay as they are", "in them"];
    this.frame.send({ type: "message", text: `${refused.join(", ")} ${verb}; nothing new is saved ${rest}.` });
  }

  private keepOption(key: string, value: string): Promise<void> {
    const { core } = this.launch;
    const option = core.kind === "own" ? core.options.find((offered) => offered.key === key) : undefined;
    if (!option) return Promise.resolve();
    return keepCoreOption(this.gameId, option, value).catch((error) => {
      console.error("option not kept", error);
      this.frame.send({ type: "message", text: "This choice counts for now, but could not be kept." });
    });
  }

  /** What a new state of this session records besides itself. */
  private stateFacts() {
    return {
      core: this.launch.core,
      coreVersion: this.coreVersion,
      sramCrc32: this.sram.sramCrc32(),
      saveFileCrc32: this.sram.saveFileCrc32() ?? this.stick?.crcOf(this.launch.core.names.wholeSaveFile) ?? null,
      cardFilesCrc32: this.sram.cardFilesCrc32(),
      patchCrc32: this.launch.patchCrc32,
    };
  }

  private async saveState(state: Uint8Array, screenshot: Uint8Array | null): Promise<void> {
    if (this.exiting) return;
    this.frame.send({ type: "pause" });
    const facts = this.stateFacts();
    const slot = await pickSlot(this.gameId, "save");
    try {
      if (slot === null || this.exiting) return;
      await writeWebState(this.launch.data, this.launch.savesDir, slot, {
        ...facts,
        state,
        screenshot,
      });
      this.frame.send({ type: "message", text: `State saved to ${slotLabel(slot)}` });
    } catch (error) {
      console.error("state not saved", error);
      this.frame.send({ type: "message", text: "Could not save the state" });
    } finally {
      this.frame.send({ type: "resume" });
    }
  }

  private async loadState(): Promise<void> {
    if (this.exiting) return;
    this.frame.send({ type: "pause" });
    const slot = await pickSlot(this.gameId, "load");
    try {
      if (slot === null || this.exiting) return;
      const read = await readWebState(this.launch.data, this.launch.savesDir, slot, this.launch.core);
      if ("refusal" in read) return this.frame.send({ type: "message", text: read.refusal });
      this.frame.send({ type: "load-state", state: read.bytes });
      this.frame.send({ type: "message", text: `Loaded ${slotLabel(slot)}` });
    } finally {
      this.frame.send({ type: "resume" });
    }
  }

  private startError(detail: string): SessionError {
    // EmulatorJS holds the whole disc in memory; our own cores read it piece by piece.
    const disc = this.launch.system.media === "disc" && this.launch.core.kind === "ejs";
    return {
      kind: "core",
      message: `${this.launch.system.displayName} game could not start`,
      detail: disc
        ? `${detail}\nLarge disc images need several GB of browser memory; a CHD copy of the disc needs much less.`
        : detail,
    };
  }

  private async finish(error: SessionError | null): Promise<void> {
    if (this.finished) return;
    this.finished = true;
    for (const timer of this.timers) clearTimeout(timer);
    document.removeEventListener("visibilitychange", this.onHidden);
    closeSlotPicker();
    const { parked, lost } = await this.sram.finish();
    const stick = await this.stick?.finish();
    if (stick) {
      parked.push(...stick.parked);
      lost.push(...stick.lost);
    }
    const lostError = lost.length > 0 ? lostSaves(lost) : (stick?.error ?? null);
    // After the in-game saves: a state can fill the storage.
    if (this.autoState && !error) {
      await writeWebState(this.launch.data, this.launch.savesDir, "auto", {
        ...this.stateFacts(),
        ...this.autoState,
      }).catch((failure) => {
        console.error("resume point not written", failure);
        error = lostError ?? { kind: "core", message: "The resume point could not be saved", detail: `Continue may be missing or lead back to an earlier point.\n${String(failure)}` };
      });
    }
    this.frame.remove();
    if (this.startedAtMs !== null) {
      const { gameId, romPath, sha1 } = this.launch;
      await recordSession({ gameId, romPath, sha1, startedAtMs: this.startedAtMs, endedAtMs: Date.now() }).catch(
        (failure) => console.error("play time not recorded", failure),
      );
    }
    error ??= lostError;
    this.onEnd();
    if (parked.length > 0) emit(WEB_EVENTS.pendingSaves, { paths: parked });
    emit<SessionEndedEvent>("session-ended", { gameId: this.gameId, error });
  }
}
