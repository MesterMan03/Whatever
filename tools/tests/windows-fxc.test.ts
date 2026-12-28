import { test } from "bun:test";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { join } from "node:path";
import { tmpdir } from "node:os";

test.skipIf(process.platform !== "win32" || process.arch !== "x64")(
  "FXC cache keys, round trip and corruption recovery",
  () => {
    const dir = mkdtempSync(join(tmpdir(), "whatever-fxc-test-"));
    const exe = join(dir, "cache-test.exe");
    try {
      execFileSync(
        "rustc",
        ["--edition=2021", "--test", join(import.meta.dir, "windows-fxc.rs"), "-o", exe],
        { cwd: dir, windowsHide: true },
      );
      execFileSync(exe, [], {
        cwd: dir,
        env: { ...process.env, LOCALAPPDATA: dir },
        windowsHide: true,
      });
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  },
  30000,
);
