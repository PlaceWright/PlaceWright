// The eight WASI preview 1 functions that Luau's C runtime imports, and nothing else:
// no file and no socket. Standard output goes to the console's log and standard error
// to its errors; the clock is the page's. `bind` must be given the module's memory
// before the C runtime starts.
let memory;
export function bind(m) { memory = m; }
const view = () => new DataView(memory.buffer);
const decoder = new TextDecoder();

export function environ_sizes_get(countPtr, sizePtr) {
  view().setUint32(countPtr, 0, true);
  view().setUint32(sizePtr, 0, true);
  return 0;
}
export function environ_get() { return 0; }
export function clock_time_get(_id, _precision, outPtr) {
  view().setBigUint64(outPtr, BigInt(Math.round(performance.now() * 1e6)), true);
  return 0;
}
export function fd_close() { return 0; }
export function fd_fdstat_get(_fd, statPtr) {
  new Uint8Array(memory.buffer, statPtr, 24).fill(0);
  view().setUint8(statPtr, 2); // a character device
  return 0;
}
export function fd_seek() { return 70; } // ESPIPE
export function fd_write(fd, iovs, iovsLen, writtenPtr) {
  let text = "", total = 0;
  for (let i = 0; i < iovsLen; i++) {
    const ptr = view().getUint32(iovs + i * 8, true);
    const len = view().getUint32(iovs + i * 8 + 4, true);
    text += decoder.decode(new Uint8Array(memory.buffer, ptr, len));
    total += len;
  }
  (fd === 2 ? console.error : console.log)(text);
  view().setUint32(writtenPtr, total, true);
  return 0;
}
export function proc_exit(code) { throw new Error("proc_exit " + code); }
