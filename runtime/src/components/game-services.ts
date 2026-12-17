import { _native } from "../transport.ts";

export type GameProvider = "none" | "steam" | "gameCenter";
export type GameServiceStatus = "unavailable" | "loading" | "signedOut" | "ready";
export type AchievementStatus =
  | "unavailable"
  | "loading"
  | "locked"
  | "pending"
  | "unlocked"
  | "failed";
export type SubmissionStatus = "unavailable" | "idle" | "pending" | "submitted" | "failed";

function call(action: string, args: object = {}) {
  return _native("game_services", { action, ...args });
}

/** Live state of the game's configured client service. Only core can use it. */
export const GameServices = {
  get provider(): GameProvider {
    return call("provider");
  },
  get status(): GameServiceStatus {
    return call("status");
  },
  get ready(): boolean {
    return call("status") === "ready";
  },
};

/** Keys are stable game IDs from the project's achievement table. */
export const Achievements = {
  status(key: string): AchievementStatus {
    return call("achievement", { key });
  },
  /** True when queued, pending or already earned. Check status for completion. */
  unlock(key: string): boolean {
    return call("unlock", { key });
  },
  /** Request the native achievements panel on a fresh player press. */
  show(): boolean {
    return call("showAchievements");
  },
};

export const Leaderboards = {
  /** Queue a signed 32-bit score. Poll status before submitting another. */
  submit(key: string, score: number): boolean {
    return (
      Number.isInteger(score) &&
      score >= -2147483648 &&
      score <= 2147483647 &&
      call("submit", { key, score })
    );
  },
  /** Last submission in this session. Submitted does not imply a new best. */
  status(key: string): SubmissionStatus {
    return call("submission", { key });
  },
};

export const Steam = {
  get overlayEnabled(): boolean {
    return call("overlayEnabled");
  },
  get isSteamDeck(): boolean {
    return call("steamDeck");
  },
  /** Requires a fresh player press. */
  openOverlay(panel: "friends" | "community"): boolean {
    return call("overlay", { panel });
  },
};

export const GameCenter = {
  /** Requires a fresh player press. */
  showDashboard(): boolean {
    return call("dashboard");
  },
  /** Show the system access point in menus and hide it during play. */
  setAccessPointVisible(visible: boolean): boolean {
    return call("accessPoint", { visible });
  },
};
