"""Start the signed player without a window and wait for an actual script callback."""

import os
import subprocess
import sys
import tempfile
import time

with tempfile.TemporaryFile() as log, subprocess.Popen(
    [sys.argv[1], "--project", sys.argv[2], "--mode", "server"],
    env={**os.environ, "RUST_LOG": "whatever_engine=info"},
    stdin=subprocess.PIPE, stdout=log, stderr=subprocess.STDOUT,
) as child:
    try:
        deadline = time.monotonic() + 30
        while child.poll() is None and time.monotonic() < deadline:
            if b"SIGNED_EDITOR_READY" in os.pread(log.fileno(), 1024 * 1024, 0):
                child.communicate(b"quit\n", timeout=10)
                if child.returncode == 0:
                    break
            time.sleep(0.1)
        else:
            raise SystemExit("Signed player did not run the test script successfully")
    finally:
        if child.poll() is None:
            child.kill()
            child.wait()
        log.seek(0)
        print(log.read().decode(errors="replace"))
