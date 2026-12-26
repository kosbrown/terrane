# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 the Terrane authors

"""Tests of terrane_live_link.protocol (no Blender needed).

Run: python3 -m unittest discover -s tools/blender-addon/tests
"""

import json
import os
import socket
import struct
import sys
import tempfile
import threading
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "terrane_live_link"))
import protocol  # noqa: E402


def header(width=3, height=2, color=False, generation=1):
    px = width * height * 4
    return {
        "protocol": 1, "generation": generation, "width": width, "height": height,
        "pixel_m": 10.0, "origin_m": [0.0, 0.0], "height_range_m": [0.0, 5.0],
        "rows": "north_first", "source": "Noise",
        "height_bytes": px, "color_bytes": px if color else 0,
    }


def stream_message(h):
    body = json.dumps(h).encode()
    heights = struct.pack("<%df" % (h["width"] * h["height"]), *range(h["width"] * h["height"]))
    color = bytes(range(h["color_bytes"]))
    return protocol.STREAM_MAGIC + struct.pack("<I", len(body)) + body + heights + color


class HeaderTests(unittest.TestCase):
    def test_a_good_header_passes(self):
        protocol.check_header(header(color=True))

    def test_sizes_that_do_not_match_are_refused(self):
        h = header()
        h["height_bytes"] += 1
        with self.assertRaises(protocol.LinkError):
            protocol.check_header(h)
        h = header()
        h["protocol"] = 2
        with self.assertRaises(protocol.LinkError):
            protocol.check_header(h)


class StreamTests(unittest.TestCase):
    def test_frames_split_at_any_byte_are_put_back_together(self):
        data = stream_message(header(color=True, generation=1)) + stream_message(header(generation=2))
        parser = protocol.StreamParser()
        frames = []
        for i in range(len(data)):
            frames += parser.feed(data[i:i + 1])
        self.assertEqual([f.generation for f in frames], [1, 2])
        self.assertEqual(len(frames[0].color_rgba8), 24)
        self.assertIsNone(frames[1].color_rgba8)
        self.assertEqual(struct.unpack("<f", frames[1].heights[4:8])[0], 1.0)

    def test_a_stream_out_of_step_is_an_error(self):
        with self.assertRaises(protocol.LinkError):
            protocol.StreamParser().feed(b"HTTP/1.1 200 OK\r\n")


class FolderTests(unittest.TestCase):
    def write(self, folder, h, height_file="terrane-live-1.height.f32"):
        with open(os.path.join(folder, height_file), "wb") as f:
            f.write(b"\0" * h["height_bytes"])
        h = dict(h, height_file=height_file, color_file=None)
        with open(os.path.join(folder, protocol.MANIFEST_NAME), "w") as f:
            json.dump(h, f)

    def test_the_manifest_gives_the_frame_once(self):
        with tempfile.TemporaryDirectory() as d:
            self.assertIsNone(protocol.read_folder(d))
            self.write(d, header(generation=4))
            frame = protocol.read_folder(d)
            self.assertEqual(frame.generation, 4)
            self.assertEqual(len(frame.heights), 24)
            self.assertIsNone(protocol.read_folder(d, last_generation=4))

    def test_a_file_name_with_a_folder_part_is_refused(self):
        with tempfile.TemporaryDirectory() as d:
            self.write(d, header())
            with open(os.path.join(d, protocol.MANIFEST_NAME)) as f:
                m = json.load(f)
            m["height_file"] = "../../etc/passwd"
            with open(os.path.join(d, protocol.MANIFEST_NAME), "w") as f:
                json.dump(m, f)
            with self.assertRaises(protocol.LinkError):
                protocol.read_folder(d)


class AddressTests(unittest.TestCase):
    def test_only_loopback_addresses_are_accepted(self):
        self.assertEqual(protocol.local_tcp_address("127.0.0.1:4000"), ("127.0.0.1", 4000))
        self.assertEqual(protocol.local_tcp_address("[::1]:4000"), ("::1", 4000))
        for bad in ("0.0.0.0:4000", "192.168.1.2:4000", "example.com:80", "8.8.8.8:53", "nonsense",
                    "[::]:4000", "[::ffff:10.0.0.1]:4000", "[fe80::1%lo]:4000", "localhost:4000",
                    "127.0.0.1:0", "127.0.0.1:99999", "127.0.0.1:-1", "127.0.0.1: 80",
                    "127.0.0.1:\uff18\uff10", "127.0.0.1:\u0665"):
            with self.assertRaises(protocol.LinkError, msg=bad):
                protocol.local_tcp_address(bad)

    def test_a_connection_file_with_a_network_address_is_refused(self):
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "live-link.json")
            with open(path, "w") as f:
                json.dump({"protocol": 1, "kind": "tcp", "address": "10.0.0.5:9", "token": "t"}, f)
            with self.assertRaises(protocol.LinkError):
                protocol.read_connection_file(path)


    def write_info(self, d, info, mode=0o600):
        path = os.path.join(d, "live-link.json")
        with open(path, "w") as f:
            json.dump(info, f)
        os.chmod(path, mode)
        return path

    def test_a_connection_file_that_others_can_change_is_refused(self):
        info = {"protocol": 1, "kind": "tcp", "address": "127.0.0.1:9", "token": "t"}
        with tempfile.TemporaryDirectory() as d:
            self.assertEqual(protocol.read_connection_file(self.write_info(d, info))["token"], "t")
            for mode in (0o666, 0o620, 0o602):
                with self.assertRaises(protocol.LinkError, msg=oct(mode)) as e:
                    protocol.read_connection_file(self.write_info(d, info, mode))
                self.assertIn("other users", str(e.exception))

    def test_a_connection_file_of_another_user_is_refused(self):
        st = os.stat_result((0o100600, 0, 0, 1, os.getuid() + 1, 0, 0, 0, 0, 0))
        with self.assertRaises(protocol.LinkError) as e:
            protocol._check_private("live-link.json", st)
        self.assertIn("another user", str(e.exception))

    def test_a_bad_unix_path_or_token_is_a_link_error(self):
        # each of these made StreamClient raise TypeError or UnicodeEncodeError, which
        # escaped the add-on's timer
        bad = [
            {"kind": "unix", "address": 5, "token": "t"},
            {"kind": "unix", "address": "", "token": "t"},
            {"kind": "unix", "address": "/tmp/a\0b", "token": "t"},
            {"kind": "tcp", "address": "127.0.0.1:9", "token": "caf\u00e9"},
            {"kind": "tcp", "address": "127.0.0.1:9", "token": "a b"},
            {"kind": "tcp", "address": "127.0.0.1:9", "token": "a\nGET / HTTP/1.0"},
            {"kind": "tcp", "address": "127.0.0.1:9", "token": "a" * 257},
            {"kind": "tcp", "address": "127.0.0.1:9", "token": ["t"]},
        ]
        with tempfile.TemporaryDirectory() as d:
            for info in bad:
                info["protocol"] = 1
                with self.assertRaises(protocol.LinkError, msg=repr(info)):
                    protocol.read_connection_file(self.write_info(d, info))


class HandshakeTests(unittest.TestCase):
    """Against a small stand-in server that answers like Terrane's."""

    def serve(self, answer, then=b""):
        listener = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        listener.bind(("127.0.0.1", 0))
        listener.listen(1)
        got = {}

        def run():
            conn, _ = listener.accept()
            line = b""
            while not line.endswith(b"\n"):
                line += conn.recv(1)
            got["hello"] = line
            conn.sendall(answer + then)
            got["conn"] = conn

        t = threading.Thread(target=run)
        t.start()
        info = {"protocol": 1, "kind": "tcp", "token": "secret",
                "address": "127.0.0.1:%d" % listener.getsockname()[1]}
        return info, t, got, listener

    def test_the_client_sends_the_token_and_reads_frames(self):
        info, t, got, listener = self.serve(b"OK\n", stream_message(header(generation=9)))
        client = protocol.StreamClient(info)
        t.join()
        self.assertEqual(got["hello"], b"TERRANE-LIVE/1 secret\n")
        frame = None
        for _ in range(200):
            frame = client.poll() or frame
            if frame:
                break
            threading.Event().wait(0.01)
        self.assertEqual(frame.generation, 9)
        client.close()
        got["conn"].close()
        listener.close()

    def test_a_refusal_is_an_error_with_the_reason(self):
        info, t, got, listener = self.serve(b"ERR wrong token\n")
        with self.assertRaises(protocol.LinkError) as e:
            protocol.StreamClient(info)
        t.join()
        self.assertIn("wrong token", str(e.exception))
        got["conn"].close()
        listener.close()


if __name__ == "__main__":
    unittest.main()
