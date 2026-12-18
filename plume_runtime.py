"""Shared paths and IPC for the Plume session utilities."""

import json
import os
import socket
import struct
import tempfile
import time
from pathlib import Path

CONFIG = Path(os.environ.get("XDG_CONFIG_HOME") or Path.home() / ".config") / "plume"
HERE = Path(__file__).resolve().parent
DEFAULT_ROOT = HERE if (HERE / "config").is_dir() else HERE.parent.parent / "share/plume"
ROOT = Path(os.environ.get("PLUME_ROOT") or DEFAULT_ROOT)


def write_changed(path: Path, text: str) -> bool:
    """Replace generated files atomically and avoid spurious reloads."""
    try:
        if path.read_text(encoding="utf-8") == text:
            return False
    except (FileNotFoundError, UnicodeError):
        pass
    path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, mode="w", encoding="utf-8",
                                     delete=False) as stream:
        try:
            stream.write(text)
            stream.close()
            os.replace(stream.name, path)
        except BaseException:
            Path(stream.name).unlink(missing_ok=True)
            raise
    return True


def preferences(filename: str) -> dict[str, str]:
    """Read simple Plume preferences, including single-section key files."""
    try:
        lines = (CONFIG / filename).read_text(encoding="utf-8", errors="replace").splitlines()
    except OSError:
        return {}
    values = {}
    for line in lines:
        key, separator, value = line.partition("=")
        if separator and not key.lstrip().startswith(("#", ";")):
            values[key.strip()] = value.strip()
    return values


def runtime() -> Path:
    directory = os.environ.get("PLUME_RUNTIME")
    if not directory:
        raise RuntimeError("Команда доступна внутри сессии Plume")
    return Path(directory)


def request(action: str, **options) -> bool:
    """Send a fixed command to this session's supervisor only."""
    if not os.environ.get("PLUME_RUNTIME"):
        return False
    try:
        with socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM) as client:
            client.settimeout(1)
            data = json.dumps({"action": action, **options}).encode()
            client.sendto(data, str(runtime() / "control"))
        return True
    except OSError:
        return False


def wayfire_socket() -> socket.socket:
    path = os.environ.get("WAYFIRE_SOCKET")
    if not path:
        raise OSError("Нет подключения к Wayfire")
    connection = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    connection.settimeout(1)
    try:
        # Waybar can fill the compositor's socket backlog as several outputs
        # appear together. Only retry connect, never replay a sent command.
        for delay in (0.01, 0.02, 0.04, 0.08, 0.16):
            try:
                connection.connect(path)
                return connection
            except BlockingIOError:
                time.sleep(delay)
        connection.connect(path)
        return connection
    except OSError:
        connection.close()
        raise


def send_message(connection: socket.socket, method: str, data: dict) -> None:
    content = json.dumps({"method": method, "data": data}).encode()
    connection.sendall(struct.pack("<I", len(content)) + content)


def receive_message(connection: socket.socket):
    def read(size: int) -> bytes:
        buf = bytearray()
        while len(buf) < size:
            part = connection.recv(size - len(buf))
            if not part:
                raise ConnectionError("Соединение с Wayfire прервано")
            buf.extend(part)
        return bytes(buf)

    size, = struct.unpack("<I", read(4))
    if size > 8 * 1024 * 1024:
        raise ValueError("Слишком большой ответ Wayfire")
    return json.loads(read(size))


def call(method: str, data: dict | None = None):
    with wayfire_socket() as connection:
        send_message(connection, method, data or {})
        return receive_message(connection)
