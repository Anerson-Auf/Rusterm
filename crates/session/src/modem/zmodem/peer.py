"""Bridge anonymous pipes for the Windows lrzsz interoperability test."""

import os
import subprocess
import sys
import threading


def send(process):
    try:
        while chunk := os.read(0, 4096):
            process.stdin.write(chunk)
            process.stdin.flush()
    except BrokenPipeError:
        pass
    finally:
        process.stdin.close()


if sys.argv[1] not in ("rz", "sz"):
    raise SystemExit(2)

with subprocess.Popen(sys.argv[1:], stdin=subprocess.PIPE, stdout=subprocess.PIPE) as peer:
    threading.Thread(target=send, args=(peer,), daemon=True).start()
    while data := peer.stdout.read1(8192):
        sys.stdout.buffer.write(data)
        sys.stdout.buffer.flush()
    sys.exit(peer.wait())
