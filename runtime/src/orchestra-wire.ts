// Encode a value before enqueueing. Only plain data may cross a VM boundary.
// An array wrapper distinguishes typed buffers and user-supplied object keys.
const arrays = {
  Uint8Array,
  Int8Array,
  Uint16Array,
  Int16Array,
  Uint32Array,
  Int32Array,
  Float32Array,
  Float64Array,
  Uint8ClampedArray,
};
function pack(value: any, depth = 0): any {
  if (depth > 64) throw Error("Orchestra input is too deep or cyclic");
  if (
    value === null ||
    typeof value === "string" ||
    typeof value === "boolean" ||
    Number.isFinite(value)
  )
    return value;
  if (value === undefined) return ["u"];
  if (Array.isArray(value)) return ["a", ...value.map((x) => pack(x, depth + 1))];
  if (ArrayBuffer.isView(value) && Object.hasOwn(arrays, value.constructor.name))
    return [
      "b",
      value.constructor.name,
      Array.from(value as any, (n) => {
        if (!Number.isFinite(n)) throw Error("Non-finite Orchestra element");
        return n;
      }),
    ];
  if (
    typeof value === "object" &&
    (Object.getPrototypeOf(value) === Object.prototype || Object.getPrototypeOf(value) === null)
  )
    return ["o", Object.entries(value).map(([k, v]) => [k, pack(v, depth + 1)])];
  throw Error("Orchestra expects plain data, finite numbers or numeric typed arrays");
}
function unpack(data: any): any {
  if (!Array.isArray(data)) return data;
  if (data[0] === "u") return undefined;
  if (data[0] === "a") return data.slice(1).map(unpack);
  if (data[0] === "o")
    return Object.fromEntries(data[1].map(([k, v]: [string, unknown]) => [k, unpack(v)]));
  if (data[0] === "b" && Object.hasOwn(arrays, data[1]) && Array.isArray(data[2]))
    return new arrays[data[1] as keyof typeof arrays](data[2]);
  throw Error("Invalid Orchestra value");
}
export function encode(value: unknown): string {
  return JSON.stringify(pack(value));
}
export function decode(value: string): any {
  return unpack(JSON.parse(value));
}

export class Harmony<out T> {
  private data: string | undefined;
  constructor(value: T) {
    this.data = encode(value);
  }
  read(): string {
    if (this.data === undefined) throw Error("Harmony has been released");
    return this.data;
  }
  release(): void {
    this.data = undefined;
  }
}
export class Baton<T> extends Harmony<T> {
  override read(): string {
    const data = super.read();
    this.release();
    return data;
  }
}
