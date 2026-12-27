// What translated code needs from the page: modules, and tables for their functions.
// `core` gives the core's exports.
export function translatedCode(core) {
  const tables = new Map();
  const free = [];
  const bytes = (at, size) => new Uint8Array(core().memory.buffer, at, size);
  function instance(at, size, own) {
    const jit = { memory: core().memory, core: core().__indirect_function_table, own };
    return new WebAssembly.Instance(new WebAssembly.Module(bytes(at, size)), { jit });
  }
  return {
    open(at, size) {
      const own = new WebAssembly.Table({ element: "anyfunc", initial: 1 });
      const { enter } = instance(at, size, own).exports;
      const functions = core().__indirect_function_table;
      const number = free.pop() ?? functions.grow(1);
      functions.set(number, enter);
      tables.set(number, own);
      return number;
    },
    add(number, at, size, end) {
      const own = tables.get(number);
      if (own.length < end) own.grow(Math.max(end - own.length, own.length));
      instance(at, size, own);
      return true;
    },
    forget(number, from, end) {
      const own = tables.get(number);
      for (let i = from; i < end; i++) own.set(i, null);
    },
    close(number) {
      core().__indirect_function_table.set(number, null);
      tables.delete(number);
      free.push(number);
    },
  };
}
