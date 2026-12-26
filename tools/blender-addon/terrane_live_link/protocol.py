# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 the Terrane authors

"""Reading the frames of Terrane's live link, without Blender (HL31).

Terrane sends the viewed height and its colour in two ways (see the Rust side in
crates/terrane-app/src/live_link/):

* Watched folder: ``terrane-live.json`` (the manifest, written last) names
  ``terrane-live-<generation>.height.f32`` (f32 little endian, rows north first) and
  ``terrane-live-<generation>.color.png``. Every file is written to a temporary name
  and renamed, so a file that exists is complete.
* Local socket: a Unix socket or 127.0.0.1, never another address. The client sends
  ``TERRANE-LIVE/1 <token>`` and a newline; the server answers ``OK`` and then sends
  frames: ``TLF1``, the header length (u32 little endian), the header JSON, the
  heights and the RGBA8 colour (rows north first).

The address and the token are in the connection file ``live-link.json`` of Terrane's
config folder (mode 0600). This module connects only to local addresses.
"""

import ipaddress
import json
import os
import socket
import struct

PROTOCOL_VERSION = 1
MANIFEST_NAME = "terrane-live.json"
CONNECTION_FILE = "live-link.json"
HELLO_PREFIX = "TERRANE-LIVE/1 "
STREAM_MAGIC = b"TLF1"
# Time for the connect and the server's answer, in seconds.
CONNECT_TIMEOUT_S = 2.0
# Longest header JSON accepted, in bytes (a header is about 300 bytes).
MAX_HEADER_BYTES = 1 << 16
# Largest picture accepted, in pixels per side (Terrane's preview is at most 16384).
MAX_SIDE_PX = 1 << 15
# Bytes asked of the socket per read.
READ_CHUNK = 1 << 20


class LinkError(Exception):
    """A frame or a connection that cannot be used; the message says why."""


class Frame:
    """One picture: the header dict, heights (bytes, f32 LE, north first) and colour.

    ``color_rgba8`` holds raw RGBA8 bytes (socket); ``color_path`` names a PNG file
    (folder). At most one of them is set.
    """

    def __init__(self, header, heights, color_rgba8=None, color_path=None):
        self.header = header
        self.heights = heights
        self.color_rgba8 = color_rgba8
        self.color_path = color_path

    @property
    def generation(self):
        return self.header["generation"]

    @property
    def size(self):
        return self.header["width"], self.header["height"]


def check_header(header):
    """Raise LinkError unless ``header`` is a frame header this module can read."""
    if not isinstance(header, dict):
        raise LinkError("the header is not a JSON object")
    if header.get("protocol") != PROTOCOL_VERSION:
        raise LinkError("protocol %r is not supported (expected %d)"
                        % (header.get("protocol"), PROTOCOL_VERSION))
    if header.get("rows") != "north_first":
        raise LinkError("unknown row order %r" % header.get("rows"))
    for key in ("generation", "width", "height", "height_bytes", "color_bytes"):
        if not isinstance(header.get(key), int) or header[key] < 0:
            raise LinkError("header field %r is missing or not a whole number" % key)
    w, h = header["width"], header["height"]
    if not (0 < w <= MAX_SIDE_PX and 0 < h <= MAX_SIDE_PX):
        raise LinkError("picture size %d x %d is out of range" % (w, h))
    if header["height_bytes"] != w * h * 4:
        raise LinkError("height_bytes does not match the picture size")
    if header["color_bytes"] not in (0, w * h * 4):
        raise LinkError("color_bytes does not match the picture size")
    if not isinstance(header.get("pixel_m"), (int, float)) or header["pixel_m"] <= 0:
        raise LinkError("pixel_m must be a positive number")


# ---- watched folder ----

def read_folder(folder, last_generation=None):
    """The newest frame in ``folder``; None when there is none or it is not newer.

    Raises LinkError for a manifest or files that cannot be used.
    """
    path = os.path.join(folder, MANIFEST_NAME)
    try:
        with open(path, "rb") as f:
            header = json.loads(f.read().decode("utf-8"))
    except FileNotFoundError:
        return None
    except (OSError, ValueError) as e:
        raise LinkError("cannot read %s: %s" % (path, e))
    check_header(header)
    if last_generation is not None and header["generation"] == last_generation:
        return None
    heights = _read_named(folder, header.get("height_file"))
    if len(heights) != header["height_bytes"]:
        raise LinkError("the height file has %d bytes, expected %d"
                        % (len(heights), header["height_bytes"]))
    color_path = None
    if header.get("color_file"):
        color_path = _safe_join(folder, header["color_file"])
        if not os.path.isfile(color_path):
            raise LinkError("the colour file %s is missing" % header["color_file"])
    return Frame(header, heights, color_path=color_path)


def _safe_join(folder, name):
    """``folder/name`` for a plain file name; anything with a folder part is refused."""
    if not isinstance(name, str) or not name or os.path.basename(name) != name or name in (".", ".."):
        raise LinkError("bad file name %r in the manifest" % (name,))
    return os.path.join(folder, name)


def _read_named(folder, name):
    path = _safe_join(folder, name)
    try:
        with open(path, "rb") as f:
            return f.read()
    except OSError as e:
        raise LinkError("cannot read %s: %s" % (path, e))


# ---- local socket ----

def default_connection_file():
    """``$XDG_CONFIG_HOME/terrane/live-link.json``, else ``~/.config/terrane/live-link.json``."""
    base = os.environ.get("XDG_CONFIG_HOME")
    if not base or not os.path.isabs(base):
        base = os.path.join(os.path.expanduser("~"), ".config")
    return os.path.join(base, "terrane", CONNECTION_FILE)


# Longest token accepted, in characters (Terrane's token has 64).
MAX_TOKEN_CHARS = 256


def read_connection_file(path):
    """The connection info (dict with kind, address, token); refuses non-local addresses.

    The file must belong to this user and other users must not be able to change it:
    otherwise another user could send the add-on to a server of theirs.
    """
    try:
        with open(path, "rb") as f:
            _check_private(path, os.fstat(f.fileno()))
            info = json.loads(f.read().decode("utf-8"))
    except FileNotFoundError:
        raise LinkError("%s does not exist: switch on the socket in Terrane "
                        "(File > Live link to Blender...)" % path)
    except (OSError, ValueError) as e:
        raise LinkError("cannot read %s: %s" % (path, e))
    if not isinstance(info, dict) or info.get("protocol") != PROTOCOL_VERSION:
        raise LinkError("%s is not a live-link file of protocol %d" % (path, PROTOCOL_VERSION))
    if info.get("kind") == "tcp":
        local_tcp_address(info.get("address"))
    elif info.get("kind") == "unix":
        address = info.get("address")
        if not isinstance(address, str) or not address or "\0" in address:
            raise LinkError("bad socket path %r" % (address,))
    else:
        raise LinkError("unknown socket kind %r" % info.get("kind"))
    token = info.get("token")
    if not isinstance(token, str) or not token:
        raise LinkError("the connection file has no token")
    # printable ASCII without spaces: the hello line is ASCII and ends at the newline
    if len(token) > MAX_TOKEN_CHARS or not all("!" <= c <= "~" for c in token):
        raise LinkError("the token in the connection file is not valid")
    return info


def _check_private(path, st):
    """LinkError unless the file ``st`` describes is this user's and only this user can change it."""
    if hasattr(os, "getuid") and st.st_uid != os.getuid():
        raise LinkError("%s belongs to another user; the add-on does not use it" % path)
    if st.st_mode & 0o022:
        raise LinkError("other users can change %s; the add-on does not use it" % path)


def local_tcp_address(address):
    """(host, port) of ``address``; LinkError unless the host is a loopback address."""
    if not isinstance(address, str) or ":" not in address:
        raise LinkError("bad address %r" % (address,))
    host, _, port_text = address.rpartition(":")
    host = host.strip("[]")
    try:
        ip = ipaddress.ip_address(host)
    except ValueError:
        raise LinkError("bad address %r" % address)
    # only digits, and in range: socket.connect raises OverflowError (not OSError) otherwise
    if not (port_text.isascii() and port_text.isdigit()) or not 0 < int(port_text) < 65536:
        raise LinkError("bad port in address %r" % address)
    port = int(port_text)
    if not ip.is_loopback:
        raise LinkError("%s is not a local address; the live link connects only on this computer"
                        % address)
    return host, port


class StreamParser:
    """Collects bytes of the stream and returns complete frames."""

    def __init__(self):
        self._buffer = bytearray()

    def feed(self, data):
        """Add bytes; return the list of frames they completed (oldest first)."""
        self._buffer += data
        frames = []
        while True:
            frame = self._take_frame()
            if frame is None:
                return frames
            frames.append(frame)

    def _take_frame(self):
        buf = self._buffer
        if len(buf) < 8:
            return None
        if bytes(buf[:4]) != STREAM_MAGIC:
            raise LinkError("the stream is out of step (no frame mark)")
        (header_len,) = struct.unpack_from("<I", buf, 4)
        if header_len > MAX_HEADER_BYTES:
            raise LinkError("frame header of %d bytes is too long" % header_len)
        if len(buf) < 8 + header_len:
            return None
        try:
            header = json.loads(bytes(buf[8:8 + header_len]).decode("utf-8"))
        except ValueError as e:
            raise LinkError("bad frame header: %s" % e)
        check_header(header)
        start = 8 + header_len
        end = start + header["height_bytes"] + header["color_bytes"]
        if len(buf) < end:
            return None
        heights = bytes(buf[start:start + header["height_bytes"]])
        color = bytes(buf[start + header["height_bytes"]:end]) or None
        del buf[:end]
        return Frame(header, heights, color_rgba8=color)


class StreamClient:
    """A connection to Terrane's live-link socket."""

    def __init__(self, info):
        self.info = info
        self.parser = StreamParser()
        self.sock = _connect(info)
        try:
            _handshake(self.sock, info["token"])
        except Exception:
            self.sock.close()
            raise
        self.sock.setblocking(False)

    def poll(self):
        """The newest complete frame received since the last call, or None.

        Raises LinkError when Terrane closed the connection.
        """
        newest = None
        while True:
            try:
                data = self.sock.recv(READ_CHUNK)
            except (BlockingIOError, InterruptedError):
                return newest
            except OSError as e:
                raise LinkError("the connection failed: %s" % e)
            if not data:
                raise LinkError("Terrane closed the connection")
            frames = self.parser.feed(data)
            if frames:
                newest = frames[-1]

    def close(self):
        self.sock.close()


def _connect(info):
    if info["kind"] == "unix":
        sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        target = info["address"]
    else:
        host, port = local_tcp_address(info["address"])
        family = socket.AF_INET6 if ":" in host else socket.AF_INET
        sock = socket.socket(family, socket.SOCK_STREAM)
        target = (host, port)
    sock.settimeout(CONNECT_TIMEOUT_S)
    try:
        sock.connect(target)
    except OSError as e:
        sock.close()
        raise LinkError("cannot connect to %s: %s" % (info["address"], e))
    return sock


def _handshake(sock, token):
    sock.sendall((HELLO_PREFIX + token + "\n").encode("ascii"))
    line = bytearray()
    while not line.endswith(b"\n"):
        try:
            chunk = sock.recv(1)
        except OSError as e:
            raise LinkError("no answer from Terrane: %s" % e)
        if not chunk:
            break
        line += chunk
        if len(line) > 256:
            break
    answer = line.decode("utf-8", "replace").strip()
    if answer != "OK":
        raise LinkError("Terrane refused the connection: %s" % (answer or "no answer"))
