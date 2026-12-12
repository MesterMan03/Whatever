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
export interface WrapContext<S = any, A = Record<string, any>, R = any>
  extends MixinContext<S, A, R> {
  next(): R;
  original(): R;
}
export type RedirectContext = WrapContext;
export type InjectionOptions = {
  cancellable?: boolean;
  invoke?: string;
  field?: string;
  constant?: string | number;
  ordinal?: number;
};
const marker = (_value: unknown, _context: unknown): void => {};
export function Mixin(_target: string) {
  return marker;
}
export function Inject(_method: string, _at: MixinPoint, _options?: InjectionOptions) {
  return marker;
}
export function Wrap(_method: string) {
  return marker;
}
export function Redirect(_method: string, _options: InjectionOptions) {
  return marker;
}
