// What a core that translates code needs from the page: WebAssembly modules, and tables for
// their functions (crates/nostyra-gamecube/src/jit/wasm). Import-free (node --test and the
// core's own tools run it).

/** The core's exports that translated code works with. */
export interface TranslatingCore {
  memory: WebAssembly.Memory;
  __indirect_function_table: WebAssembly.Table;
}

/** The imports named `jit`. `core` gives the core's exports, once it runs. */
export function translatedCode(core: () => TranslatingCore) {
  const tables = new Map<number, WebAssembly.Table>();
  const free: number[] = [];
  function instance(at: number, size: number, own: WebAssembly.Table): WebAssembly.Instance {
    const { memory, __indirect_function_table: functions } = core();
    const module = new WebAssembly.Module(new Uint8Array(memory.buffer as ArrayBuffer, at, size));
    return new WebAssembly.Instance(module, { jit: { memory, core: functions, own } });
  }
  function tableOf(number: number): WebAssembly.Table {
    const own = tables.get(number);
    if (!own) throw new Error(`no translated code has the number ${number}`);
    return own;
  }
  return {
    /** Starts a collection of functions; its number is that of the function that enters it. */
    open(at: number, size: number): number {
      const own = new WebAssembly.Table({ element: "anyfunc", initial: 1 });
      const { enter } = instance(at, size, own).exports;
      const functions = core().__indirect_function_table;
      const number = free.pop() ?? functions.grow(1);
      functions.set(number, enter);
      tables.set(number, own);
      return number;
    },
    /** A module that puts its functions into the collection, all below `end`. */
    add(number: number, at: number, size: number, end: number): boolean {
      const own = tableOf(number);
      if (own.length < end) own.grow(Math.max(end - own.length, own.length));
      instance(at, size, own);
      return true;
    },
    forget(number: number, from: number, end: number): void {
      const own = tableOf(number);
      for (let i = from; i < end; i++) own.set(i, null);
    },
    close(number: number): void {
      core().__indirect_function_table.set(number, null);
      tables.delete(number);
      free.push(number);
    },
  };
}
