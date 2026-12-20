import { _requireClient } from "../environment.ts";
import { _send as _sendIpc, nextReqId } from "../shared.ts";

export const _textCallbacks = new Map<
  string,
  { resolve: (value: string | null) => void; reject: (error: Error) => void }
>();
const _send = (message: unknown): void => {
  _requireClient("Window");
  _sendIpc(message);
};

export type InputMode = "default" | "game" | "pointer" | "text";
export type WindowMode = "windowed" | "borderless" | "fullscreen";
export type Upscaler =
  | "auto"
  | "nis"
  | "fsr1"
  | "fsr3"
  | "metalFxSpatial"
  | "metalFxTemporal"
  | "bilinear";

/** Scene dimensions as a fraction of the display dimensions. */
export const RenderScale = Object.freeze({
  Native: 1,
  UltraQuality: 0.77,
  Quality: 0.67,
  Balanced: 0.59,
  Performance: 0.5,
});

/** GPU presentation changes take effect at a real frame boundary.
 * Omitting a field restores its native default. */
export type PresentationOptions = {
  /** Auto prefers MetalFX on macOS and iOS, and a spatial vendor shader on DX12. fsr3 also supports Native AA at renderScale 1. */
  upscaler?: Upscaler;
  /** Fraction of output width and height rendered in 3D, from 0.5 to 1. */
  renderScale?: number;
  /** Detail recovery on NIS and FSR, from 0 to 1. */
  sharpness?: number;
  /** Add a midpoint between scene renders. Uses AMD FSR 3.1 on compatible Windows x64 DX12 systems, independently of upscaler. */
  frameGeneration?: boolean;
};

/** Window management. */
export const Window = {
  /** Select captured look, an absolute pointer, or a pointer with typed text. */
  setInputMode(mode: InputMode): void {
    _send({ type: "SetInputMode", mode });
  },
  /** Open the system text editor on Xbox. Cancel returns null. A host
   * without a native editor rejects so the client can use its own UI. */
  editText(text: string, maxLength = 4096): Promise<string | null> {
    return new Promise((resolve, reject) => {
      if (
        typeof text !== "string" ||
        !Number.isInteger(maxLength) ||
        maxLength < 1 ||
        maxLength > 16384 ||
        text.length > maxLength
      )
        throw new RangeError("Expected text within a limit of 1 to 16384 UTF-16 code units");
      const request_id = nextReqId();
      _textCallbacks.set(request_id, { resolve, reject });
      try {
        _send({ type: "EditText", request_id, text, max_length: maxLength });
      } catch (error) {
        _textCallbacks.delete(request_id);
        reject(error);
      }
    });
  },
  /** Request a normal desktop player shutdown. */
  close(): void {
    _send({ type: "CloseWindow" });
  },
  /** Set the title of the active window. */
  setTitle(title: string): void {
    _send({ type: "SetWindowTitle", title });
  },

  /** Reconstruct the scene before compositing full-resolution panels. */
  setPresentation(options: PresentationOptions = {}): void {
    const {
      upscaler = "auto",
      renderScale = 1,
      sharpness = 0.35,
      frameGeneration = false,
    } = options;
    if (
      !["auto", "nis", "fsr1", "fsr3", "metalFxSpatial", "metalFxTemporal", "bilinear"].includes(
        upscaler,
      )
    )
      throw new TypeError("Unknown upscaler");
    if (!Number.isFinite(renderScale) || renderScale < 0.5 || renderScale > 1)
      throw new RangeError("renderScale must be between 0.5 and 1");
    if (!Number.isFinite(sharpness) || sharpness < 0 || sharpness > 1)
      throw new RangeError("sharpness must be between 0 and 1");
    if (typeof frameGeneration !== "boolean")
      throw new TypeError("frameGeneration must be a boolean");
    _send({
      type: "SetPresentation",
      upscaler,
      render_scale: renderScale,
      sharpness,
      frame_generation: frameGeneration,
    });
  },

  /** Clear interpolation history on a camera cut or jump in time. */
  resetPresentation(): void {
    _send({ type: "ResetPresentation" });
  },

  /** Request a new inner window size in physical pixels. Has no effect in fullscreen modes. */
  setSize(width: number, height: number): void {
    _send({ type: "SetWindowSize", width, height });
  },

  /**
   * Set the window display mode.
   * - `"windowed"` — normal window
   * - `"borderless"` — borderless fullscreen (windowed fullscreen)
   * - `"fullscreen"` — exclusive fullscreen using the monitor's preferred video mode;
   *   falls back to borderless if no exclusive mode is available
   */
  setMode(mode: WindowMode): void {
    _send({ type: "SetWindowMode", mode });
  },
};
