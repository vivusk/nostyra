// The player page of Nostyra's own cores. It talks to the launcher page with the same
// messages as the EmulatorJS page (public/player-boot.js), so sessions, saves and the slot
// picker are the same for both; the core runs on a thread of its own (core-worker.ts).
import type { FromPlayer, OwnPlayerBoot, ToPlayer } from "../backend/web/player/player-messages";
import type { PlayerInput } from "../lib/web-input-map";
import { GameSound } from "./game-sound";
import "./own-player.css";
import { PlayerView, toggleFullscreen, type ToolbarAction } from "./player-view";
import type { FromWorker, SavedMemory, ToWorker } from "./worker-messages";

interface InputActions {
  simulate(player: number, id: number, value: number): void;
  togglePause(): void;
  save(): void;
  load(): void;
  exit(): void;
}

declare global {
  interface Window {
    /** public/player-input.js */
    NostyraPlayerInput: {
      install(input: PlayerInput, actions: InputActions): { forwardedKey(code: string, down: boolean, repeat: boolean): void };
    };
  }
}

type StateReply = { state: Uint8Array | null; screenshot: Uint8Array | null };

const post = (message: FromPlayer, transfer: Transferable[] = []) =>
  window.parent.postMessage({ from: "player", ...message }, location.origin, transfer);

class Player {
  private readonly worker = new Worker(new URL("./core-worker.ts", import.meta.url), { type: "module" });
  private readonly view = new PlayerView(
    (action) => this.act(action),
    (width, height) => this.send({ type: "resize", width, height }),
  );
  private sound: GameSound | null = null;
  private keyboard: ReturnType<Window["NostyraPlayerInput"]["install"]> | null = null;
  private started = false;
  private exiting = false;
  /** Paused by the player, or by the launcher while its slot picker is open. */
  private readonly pausedBy = { player: false, launcher: false };
  private readonly states = new Map<number, (reply: StateReply) => void>();
  private requests = 0;
  private memoryArrived: (() => void)[] = [];

  constructor(private readonly boot: OwnPlayerBoot) {
    this.worker.onmessage = ({ data }: MessageEvent<FromWorker>) => this.onWorker(data);
    this.worker.onerror = (event) => this.fail(event.message || "The player could not be loaded.");
  }

  private send(message: ToWorker, transfer: Transferable[] = []): void {
    this.worker.postMessage(message, transfer);
  }

  async start(): Promise<void> {
    this.sound = await GameSound.open();
    const canvas = this.view.canvas.transferControlToOffscreen();
    const audio = this.sound.port;
    this.send({ type: "start", game: this.boot.game, canvas, audio }, [canvas, audio]);
  }

  private fail(message: string): void {
    // A core that stops in the middle of a game: what it saved last is with the launcher.
    if (this.started) this.view.show(`The game has stopped: ${message}`, 60_000);
    post({ type: "error", data: { message, fatal: true } });
  }

  private onWorker(message: FromWorker): void {
    switch (message.type) {
      case "started":
        return this.onStarted(message);
      case "aspect":
        return this.view.setAspect(message.ratio);
      case "memory":
        this.postMemory(message.memory);
        for (const done of this.memoryArrived.splice(0)) done();
        return;
      case "kept-files":
        return post({ type: "kept-files", data: { files: message.files } }, message.files.slice(0, 1).map(({ bytes }) => bytes.buffer as ArrayBuffer));
      case "state":
        this.states.get(message.request)?.(message);
        this.states.delete(message.request);
        return;
      case "message":
        return this.view.show(message.text);
      case "failed":
        return this.fail(message.message);
    }
  }

  private onStarted({ core, memory, keptFiles, notices }: Extract<FromWorker, { type: "started" }>): void {
    this.started = true;
    const notice = [this.boot.notice, ...notices].filter(Boolean).join(" ");
    if (notice) this.view.show(notice, 5000);
    const { pointer, options, game } = this.boot;
    if (pointer) this.view.enablePointer(pointer, (at) => this.send({ type: "pointer", at }));
    for (const option of options.filter(({ live }) => live)) {
      this.view.addOption(option, game.options[option.key], (value) => {
        this.send({ type: "option", key: option.key, value });
        post({ type: "core-option", data: { key: option.key, value } });
        window.focus();
      });
    }
    this.keyboard = window.NostyraPlayerInput.install(this.boot.input, {
      simulate: (player, id, value) => this.send({ type: "control", player, id, value }),
      togglePause: () => this.togglePause(),
      save: () => void this.requestSave(),
      load: () => post({ type: "load-state-request", data: {} }),
      exit: () => post({ type: "exit-request", data: {} }),
    });
    post({ type: "started", data: { core, memory, keptFiles } });
  }

  private postMemory({ battery, clock, saveFile, cards }: SavedMemory): void {
    post({ type: "sram", data: { sram: battery, rtc: clock, saveFile, cards } });
  }

  private act(action: ToolbarAction): void {
    if (action === "fullscreen") return void toggleFullscreen().catch((error) => console.warn("no full screen", error));
    if (action === "mute") return this.view.setMuted(this.sound?.toggleMute() ?? false);
    if (!this.started || this.exiting) return;
    if (action === "pause") this.togglePause();
    else if (action === "save") void this.requestSave();
    else if (action === "load") post({ type: "load-state-request", data: {} });
    else this.send({ type: "reset" });
    window.focus();
  }

  private togglePause(): void {
    this.pausedBy.player = !this.pausedBy.player;
    this.view.setPaused(this.pausedBy.player);
    if (this.pausedBy.player) this.view.show("Paused: press again to resume, hold Esc to exit");
    this.applyPause();
  }

  private applyPause(): void {
    this.send({ type: "run", running: !this.pausedBy.player && !this.pausedBy.launcher });
  }

  private state(): Promise<StateReply> {
    const request = ++this.requests;
    return new Promise((resolve) => {
      this.states.set(request, resolve);
      this.send({ type: "save-state", request });
    });
  }

  private async requestSave(): Promise<void> {
    const { state, screenshot } = await this.state();
    if (state) post({ type: "save-state-request", data: { state, screenshot } });
    else this.view.show("Could not save the state");
  }

  private readMemory(): Promise<void> {
    return new Promise((resolve) => {
      this.memoryArrived.push(resolve);
      this.send({ type: "read-memory" });
    });
  }

  private async exit(autoState: boolean): Promise<void> {
    if (this.exiting) return;
    this.exiting = true;
    if (this.started) {
      this.send({ type: "run", running: false });
      if (autoState) {
        const { state, screenshot } = await this.state();
        if (state) post({ type: "auto-state", data: { state, screenshot } });
      }
      await this.readMemory();
    }
    post({ type: "exited", data: {} });
  }

  handle(message: Exclude<ToPlayer, { type: "boot" }>): void {
    switch (message.type) {
      case "flush":
        if (this.started) this.send({ type: "read-memory" });
        return;
      case "exit":
        return void this.exit(message.autoState);
      case "load-state":
        return this.send({ type: "load-state", state: message.state });
      case "message":
        return this.view.show(message.text);
      case "pause":
      case "resume":
        this.pausedBy.launcher = message.type === "pause";
        return this.applyPause();
      case "key":
        if (!this.exiting) this.keyboard?.forwardedKey(message.code, message.down, message.repeat);
    }
  }
}

let player: Player | null = null;
window.addEventListener("message", ({ data, origin, source }: MessageEvent<ToPlayer>) => {
  if (origin !== location.origin || source !== window.parent) return;
  if (data.type !== "boot") return player?.handle(data);
  if (data.boot.kind !== "own" || player) return;
  player = new Player(data.boot);
  player.start().catch((error) => post({ type: "error", data: { message: String(error?.message ?? error), fatal: true } }));
});
post({ type: "ready", data: {} });
