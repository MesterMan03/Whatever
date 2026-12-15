import { _native } from "../transport.ts";

/** A public link on the activity. Discord accepts up to two, in order. */
export interface DiscordButton {
  /** 1–32 printable characters. */
  label: string;
  /** Absolute HTTP(S) URL, up to 512 characters. */
  url: string;
}

/** Text and image keys for the configured application's playing activity. */
export interface DiscordActivity {
  /** Omit or pass an empty list to remove the previous activity's buttons. */
  buttons?: readonly DiscordButton[];
  details?: string;
  state?: string;
  largeImage?: string;
  largeText?: string;
  smallImage?: string;
  smallText?: string;
  /** Unix milliseconds, for example Date.now(). */
  startTimestamp?: number;
  /** Unix milliseconds. When both are set, this must be after startTimestamp. */
  endTimestamp?: number;
}

/** Only the game's core mod can publish an activity or open a server invite. */
export const Discord = {
  /** Request a browser invite on a fresh player press. Pass the code alone.
   * Independent of Rich Presence. An embed can still block a new tab. */
  openInvite(code: string): boolean {
    return _native("discord", { action: "invite", code });
  },
  /** True when the desktop integration is configured for this caller. */
  get available(): boolean {
    return _native("discord", { action: "available" });
  },
  /** True after the local Discord desktop client acknowledges the connection. */
  get connected(): boolean {
    return _native("discord", { action: "connected" });
  },
  /** Replace the desired activity. True means queued, including while offline. */
  setActivity(activity: DiscordActivity): boolean {
    return _native("discord", { action: "set", activity });
  },
  /** Remove the current and pending activity. */
  clearActivity(): boolean {
    return _native("discord", { action: "clear" });
  },
};
