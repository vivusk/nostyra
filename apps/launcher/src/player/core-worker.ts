// The thread a core runs on: starts the game, runs its frames when the screen asks for
// them, draws, and sends the sound to the audio thread. Discs are read here too, because
// only a worker can read a file at once.
import { CoreModule, MEMORY, type CoreGlue, type MemoryKind } from "./core-module";
import { FramePacer } from "./frame-pacer";
import { PenState } from "./pen-state";
import { FAST_FORWARD_ID, PadState, PLAYERS } from "./pad-state";
import { PicturePainter } from "./picture-painter";
import type { FromWorker, GameStart, SavedMemory, ToAudio, ToWorker } from "./worker-messages";

/** Time per picture that fast forward fills with frames (ms); the rest is for the browser. */
const FAST_FORWARD_BUDGET = 11;
/** Files of programs are sent at most this often (ms): each time it is all of them. */
const FILES_INTERVAL = 1000;
const KINDS = Object.keys(MEMORY) as MemoryKind[];

function memoryOf(core: CoreModule): SavedMemory {
  const kinds = Object.fromEntries(KINDS.map((kind) => [kind, core.readMemory(kind)])) as Record<MemoryKind, Uint8Array | null>;
  return { ...kinds, cards: Object.fromEntries(core.namedFiles().map((name, index) => [name, core.readNamedFile(index)])) };
}

const post = (message: FromWorker, transfer: Transferable[] = []) => self.postMessage(message, { transfer });

class Game {
  private readonly pacer = new FramePacer();
  private readonly pads = new PadState();
  private readonly pen = new PenState();
  private running = true;
  /** States on their way; the game stands still for them. */
  private saving = 0;
  private fastForward = false;
  private aspect = 0;
  private sentFiles: number;
  private filesDue = 0;

  constructor(
    private readonly core: CoreModule,
    private readonly painter: PicturePainter,
    private readonly audio: MessagePort,
  ) {
    this.sentFiles = core.filesVersion;
    this.sendAudio({ gameRate: core.sampleRate });
    requestAnimationFrame(this.onRefresh);
  }

  private sendAudio(message: ToAudio): void {
    if (message instanceof Int16Array) this.audio.postMessage(message, [message.buffer]);
    else this.audio.postMessage(message);
  }

  private readonly onRefresh = (now: number) => {
    try {
      if (this.running && this.saving === 0) this.runFrames(now);
      if (now >= this.filesDue) this.sendFiles();
    } catch (error) {
      // A core that has failed once cannot go on.
      return fail(error);
    }
    requestAnimationFrame(this.onRefresh);
  };

  private runFrames(now: number): void {
    this.core.setTime(new Date());
    for (let player = 0; player < PLAYERS; player++) this.core.setPad(player, this.pads.pad(player));
    const due = this.pacer.framesDue(now, this.core.fps);
    if (this.fastForward) {
      this.core.setPointer(this.pen.next());
      const end = performance.now() + FAST_FORWARD_BUDGET;
      do this.core.run(false, false);
      while (performance.now() < end);
    } else if (due === 0) return;
    for (let left = this.fastForward ? 1 : due; left > 0; left--) {
      this.core.setPointer(this.pen.next());
      this.core.run(left === 1, true);
      const samples = this.core.samples();
      if (samples.length > 0) this.sendAudio(samples);
    }
    const picture = this.core.picture();
    if (picture) this.painter.paint(picture);
    this.tellAspect();
    const message = this.core.takeMessage();
    if (message) post({ type: "message", text: message });
  }

  private tellAspect(): void {
    const ratio = this.core.aspectRatio;
    if (ratio === this.aspect) return;
    this.aspect = ratio;
    post({ type: "aspect", ratio });
  }

  private sendFiles(): void {
    const version = this.core.filesVersion;
    if (version === this.sentFiles) return;
    const files = this.core.readFiles();
    post({ type: "kept-files", files }, files.slice(0, 1).map(({ bytes }) => bytes.buffer as ArrayBuffer));
    [this.sentFiles, this.filesDue] = [version, performance.now() + FILES_INTERVAL];
  }

  async handle(message: Exclude<ToWorker, { type: "start" }>): Promise<void> {
    switch (message.type) {
      case "control":
        if (message.id === FAST_FORWARD_ID) this.fastForward = message.value !== 0;
        else this.pads.set(message.player, message.id, message.value);
        return;
      case "pointer":
        if (message.at) this.pen.touch(message.at);
        else this.pen.lift();
        return;
      case "option":
        return this.core.setOption(message.key, message.value);
      case "run":
        this.running = message.running;
        this.pacer.restart();
        return;
      case "resize":
        return this.painter.resize(message.width, message.height);
      case "reset":
        return this.core.reset();
      case "load-state":
        if (!this.core.loadState(message.state)) post({ type: "message", text: "This state cannot be loaded here." });
        return;
      case "read-memory":
        this.sendFiles();
        return post({ type: "memory", memory: memoryOf(this.core) });
      case "save-state": {
        const [state, screenshot] = await this.save();
        return post({ type: "state", request: message.request, state, screenshot }, state ? [state.buffer] : []);
      }
    }
  }

  private async save() {
    this.saving++;
    try {
      return await Promise.all([this.core.saveState(), this.painter.screenshot().catch(() => null)]);
    } finally {
      this.saving--;
      this.pacer.restart();
    }
  }
}

async function start(game: GameStart, canvas: OffscreenCanvas, audio: MessagePort): Promise<Game> {
  const reader = new FileReaderSync();
  const module = await WebAssembly.compileStreaming(fetch(game.wasmUrl));
  const glue = game.glueUrl ? ((await import(/* @vite-ignore */ game.glueUrl)) as CoreGlue) : null;
  const core = await CoreModule.create(
    module,
    (number, offset, size) => new Uint8Array(reader.readAsArrayBuffer(game.files[number].file.slice(offset, offset + size))),
    glue,
  );
  await core.prepareDrawing();
  core.setTime(new Date());
  if (game.onDemand) game.files.forEach(({ path, file }, number) => core.addFile(number, path, file.size));
  for (const [key, value] of Object.entries(game.options)) core.setOption(key, value);
  const main = game.files.find(({ path }) => path === game.path);
  core.start(game.path, game.onDemand || !main ? new Uint8Array() : new Uint8Array(await main.file.arrayBuffer()));

  const notices: string[] = [];
  for (const kind of KINDS) {
    const saved = game.memory[kind];
    if (saved && !core.writeMemory(kind, saved)) console.warn(`the game has no room for its saved ${kind} (${saved.length} bytes)`);
  }
  core.namedFiles().forEach((name, index) => {
    const saved = game.memory.cards[name];
    if (saved && !core.writeNamedFile(index, saved)) console.warn(`${name} does not fit the memory card (${saved.length} bytes)`);
  });
  core.writeFiles(game.keptFiles);
  // As the files say, before the state brings its own.
  const memory = memoryOf(core);
  if (game.loadState && !core.loadState(game.loadState)) notices.push("The save state cannot be loaded. Started fresh.");
  const message = core.takeMessage();
  if (message) notices.push(message);
  post({ type: "started", core: core.describe(), memory, keptFiles: core.readFiles(), notices });
  return new Game(core, new PicturePainter(canvas), audio);
}

function fail(error: unknown): void {
  post({ type: "failed", message: error instanceof Error ? error.message : String(error) });
}

let game: Promise<Game> | null = null;
self.onmessage = ({ data }: MessageEvent<ToWorker>) => {
  if (data.type === "start") {
    game = start(data.game, data.canvas, data.audio);
    game.catch(fail);
  } else game?.then((running) => running.handle(data)).catch(fail);
};
