import type { ComponentRow } from "./transport.ts";

// Capture once when the engine installs the SDK. No mutable public global
// participates in dispatch after module initialization.
type Imports = {
  __readColumns(request: string): { meta: string; values: Float64Array } | null;
  __commitColumns(request: string, values: Float64Array): void;
  __writeScalar(id: string, kind: string, instance: string, field: number, value: number): void;
  __componentSync(versions: string): { meta: string; values: Float64Array } | null;
  __readPose(id: string, world: boolean): ComponentRow | null;
  __writePose(id: string, field: number, x: number, y: number, z: number, w: number): string;
  __moveMany(rows: Uint8Array): string;
  __graphicsWrite(request: string, data: Uint8Array): Uint8Array | undefined;
};
const host = globalThis as unknown as Imports;
export const readColumns = host.__readColumns;
export const commitColumns = host.__commitColumns;
export const writeScalar = host.__writeScalar;
export const componentSync = host.__componentSync;
export const readPose = host.__readPose;
export const writePose = host.__writePose;
export const moveMany = host.__moveMany;
export const graphicsWrite = host.__graphicsWrite;
export function isScalar(kind: string): boolean {
  return kind === "i32" || kind === "varint" || kind === "f64" || kind === "bool";
}
