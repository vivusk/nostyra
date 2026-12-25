// The audio thread: plays what the core's thread sends (audio-stream.ts).
import { AudioStream } from "./audio-stream";
import type { ToAudio } from "./worker-messages";

// Not in TypeScript's DOM library.
declare const sampleRate: number;
declare function registerProcessor(name: string, processor: new (options: { processorOptions: { port: MessagePort } }) => AudioWorkletProcessor): void;
declare class AudioWorkletProcessor {
  readonly port: MessagePort;
}

class GameSound extends AudioWorkletProcessor {
  private stream: AudioStream | null = null;

  constructor() {
    super();
    // The page passes on the port that the core's thread writes to.
    this.port.onmessage = (event: MessageEvent<MessagePort>) => {
      event.data.onmessage = ({ data }: MessageEvent<ToAudio>) => {
        if (data instanceof Int16Array) this.stream?.push(data);
        else this.stream = new AudioStream(data.gameRate, sampleRate);
      };
    };
  }

  process(_inputs: Float32Array[][], [[left, right]]: Float32Array[][]): boolean {
    this.stream?.read(left, right ?? new Float32Array(left.length));
    return true;
  }
}

registerProcessor("game-sound", GameSound);
