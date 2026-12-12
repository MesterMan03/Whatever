/** Compiler markers. Hooks execute inside the target module's runtime. */
export const At = {
  HEAD: "HEAD",
  TAIL: "TAIL",
  RETURN: "RETURN",
  BEFORE_INVOKE: "BEFORE_INVOKE",
  AFTER_INVOKE: "AFTER_INVOKE",
  FIELD_READ: "FIELD_READ",
  FIELD_WRITE: "FIELD_WRITE",
  CONSTANT: "CONSTANT",
} as const;
export type MixinPoint = (typeof At)[keyof typeof At];
export interface MixinContext<Self = any, Args = Record<string, any>, Result = any> {
  self: Self;
  args: Args;
  returnValue: Result;
  cancel(value?: Result): void;
}
/** HEAD runs before the method has returned a value. */
export type HeadContext<S = unknown, A = Record<string, unknown>, R = unknown> = Omit<
  MixinContext<S, A, R>,
  "returnValue"
> & { returnValue: undefined };
export interface WrapContext<S = any, A = Record<string, any>, R = any> {
  self: S;
  args: A;
  next(): R;
  original(): R;
}
export type RedirectContext<S = any, A = Record<string, any>, R = any> = WrapContext<S, A, R>;
type CallOptions = { invoke: string; ordinal?: number };
type FieldOptions = { field: string; ordinal?: number };
type ConstantOptions = { constant: string | number; ordinal?: number };
type BoundaryOptions = { cancellable?: boolean; ordinal?: number };
export type InjectionOptions = BoundaryOptions | CallOptions | FieldOptions | ConstantOptions;
type Injection =
  | [at: "HEAD", options?: { cancellable?: boolean }]
  | [at: "TAIL" | "RETURN", options?: BoundaryOptions]
  | [at: "BEFORE_INVOKE" | "AFTER_INVOKE", options: CallOptions]
  | [at: "FIELD_READ" | "FIELD_WRITE", options: FieldOptions]
  | [at: "CONSTANT", options: ConstantOptions];
const marker = (_value: unknown, _context: unknown): void => {};
export function Mixin(_target: string) {
  return marker;
}
export function Inject(_method: string, ..._injection: Injection) {
  return marker;
}
export function Wrap(_method: string) {
  return marker;
}
export function Redirect(_method: string, _options: CallOptions) {
  return marker;
}
