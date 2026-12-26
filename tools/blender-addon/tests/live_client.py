# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 the Terrane authors

"""Connect to a running Terrane live link with the add-on's own client and print the
first frame header as JSON (no Blender needed). Used by the Rust test
`live_link::tests::the_addon_client_reads_the_app_socket` and by hand.

Usage: python3 live_client.py CONNECTION_FILE [--token TOKEN] [--timeout SECONDS]
Exit codes: 0 frame received, 3 refused by Terrane, 4 no frame in time, 2 bad input.
"""

import argparse
import json
import os
import sys
import time

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "terrane_live_link"))
import protocol  # noqa: E402


def main():
    p = argparse.ArgumentParser()
    p.add_argument("connection_file")
    p.add_argument("--token", help="send this token in place of the file's")
    p.add_argument("--timeout", type=float, default=10.0)
    args = p.parse_args()
    try:
        info = protocol.read_connection_file(args.connection_file)
    except protocol.LinkError as e:
        print(e, file=sys.stderr)
        return 2
    if args.token is not None:
        info["token"] = args.token
    try:
        client = protocol.StreamClient(info)
    except protocol.LinkError as e:
        print(e, file=sys.stderr)
        return 3
    deadline = time.monotonic() + args.timeout
    while time.monotonic() < deadline:
        frame = client.poll()
        if frame is not None:
            print(json.dumps(frame.header, sort_keys=True))
            return 0
        time.sleep(0.02)
    return 4


if __name__ == "__main__":
    sys.exit(main())
