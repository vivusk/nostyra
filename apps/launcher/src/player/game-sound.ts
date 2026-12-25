// The sound output of the player page: an audio thread that the core's thread feeds
// directly.
import workletUrl from "./audio-worklet.ts?worker&url";

export class GameSound {
  private constructor(
    private readonly context: AudioContext,
    private readonly volume: GainNode,
    /** Goes to the core's thread. */
    readonly port: MessagePort,
  ) {}

  static async open(): Promise<GameSound> {
    const context = new AudioContext({ latencyHint: "interactive" });
    await context.audioWorklet.addModule(workletUrl);
    const node = new AudioWorkletNode(context, "game-sound", { numberOfInputs: 0, outputChannelCount: [2] });
    const volume = context.createGain();
    node.connect(volume).connect(context.destination);
    const channel = new MessageChannel();
    node.port.postMessage(channel.port1, [channel.port1]);
    const sound = new GameSound(context, volume, channel.port2);
    sound.wake();
    return sound;
  }

  /** Browsers may keep the sound off until the player does something on the page. */
  private wake(): void {
    const resume = () => {
      if (this.context.state === "suspended") void this.context.resume();
    };
    for (const event of ["pointerdown", "keydown"]) window.addEventListener(event, resume, true);
    resume();
  }

  /** True if it is off now. */
  toggleMute(): boolean {
    const muted = this.volume.gain.value > 0;
    this.volume.gain.value = muted ? 0 : 1;
    return muted;
  }
}
