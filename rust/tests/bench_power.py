"""Compare plume-power in fresh headless Plume sessions without injecting input."""

import argparse
import os
import sys
import time
import unittest
from collections import defaultdict
from pathlib import Path
from statistics import median

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tests"))
import nested
from plume_runtime import receive_message, send_message, wayfire_socket

APP = "plume-power"


def descendants(pid):
    # Include children started by worker threads, but count each process once.
    pending = [pid]
    seen = set()
    while pending:
        pid = pending.pop()
        if pid in seen:
            continue
        seen.add(pid)
        yield pid
        for children in Path(f"/proc/{pid}/task").glob("*/children"):
            try:
                pending.extend(map(int, children.read_text().split()))
            except (FileNotFoundError, ProcessLookupError):
                pass


class PowerSample(nested.NestedSession):
    def find_daemon(self):
        for pid in descendants(self.supervisor):
            proc = Path(f"/proc/{pid}")
            try:
                if (proc / "exe").resolve(strict=True) == (nested.ROOT / APP).resolve():
                    self.assertIn(b"--daemon", (proc / "cmdline").read_bytes().split(b"\0"))
                    self.assertEqual(os.getpgid(pid), self.session.pid)
                    return pid
            except (FileNotFoundError, ProcessLookupError):
                pass

    def memory(self, phase):
        pss = {}
        for pid in descendants(self.session.pid):
            try:
                lines = Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines()
                pss[pid] = next(int(line.split()[1]) for line in lines if line.startswith("Pss:"))
            except (FileNotFoundError, ProcessLookupError, StopIteration):
                pass  # A short-lived helper can disappear during the snapshot.
        self.values[f"plume-power {phase}, МиБ"].append(pss[self.daemon] / 1024)
        self.values[f"Сеанс {phase}, МиБ"].append(sum(pss.values()) / 1024)

    def visible(self):
        send_message(self.sock, "window-rules/list-views", None)
        pids = [v["pid"] for v in receive_message(self.sock)
                if v.get("mapped") and v.get("app-id") == APP]
        self.assertIn(pids, ([], [self.daemon]))
        return bool(pids)

    def toggle(self, show):
        self.assertNotEqual(self.visible(), show)
        start = time.perf_counter()
        child = self.start_child(nested.ROOT / APP)
        while self.visible() != show:
            if time.perf_counter() - start > 4:
                self.fail("Меню не изменило видимость за 4 секунды")
            time.sleep(0.0004)
        elapsed = (time.perf_counter() - start) * 1000
        self.assertEqual(child.wait(timeout=3), 0)
        return elapsed

    def runTest(self):
        self.assertEqual(self.env["WLR_BACKENDS"], "headless")
        self.assertEqual(self.env["PLUME_NESTED"], "1")
        self.assertEqual(self.env["WAYFIRE_SOCKET"], os.environ["WAYFIRE_SOCKET"])
        self.daemon = nested.wait_for(self.find_daemon, APP + " --daemon")
        time.sleep(1.5)
        with wayfire_socket() as self.sock:
            self.memory("до открытия")
            self.values["Первое открытие, мс"].append(self.toggle(True))
            time.sleep(0.25)
            self.memory("с открытым меню")
            self.toggle(False)
            time.sleep(0.25)
            self.memory("после закрытия")
            for _ in range(7):
                self.values["Повторное открытие, мс"].append(self.toggle(True))
                time.sleep(0.1)
                self.toggle(False)
                time.sleep(0.25)
            self.assertEqual(self.find_daemon(), self.daemon)


def measure(folder, values):
    nested.ROOT = folder.resolve(strict=True)
    sample = PowerSample()
    sample.values = values
    # Let unittest manage the private compositor and all class cleanups.
    result = unittest.TestSuite([sample]).run(unittest.TestResult())
    if not result.wasSuccessful():
        raise RuntimeError("\n".join(msg for _, msg in result.errors + result.failures))


def main():
    parser = argparse.ArgumentParser(description="Сравнить plume-power в двух сборках Plume")
    parser.add_argument("c", type=Path)
    parser.add_argument("rust", type=Path)
    args = parser.parse_args()
    c, rust = defaultdict(list), defaultdict(list)
    variants = [(args.c, c), (args.rust, rust)]
    for i in range(6):
        print(f"Пара сеансов {i + 1} из 6", flush=True)
        for folder, values in variants:
            measure(folder, values)
        variants.reverse()

    print("Медианы PSS и времени до появления окна в Wayfire (C → Rust)")
    for name in c:
        before, after = median(c[name]), median(rust[name])
        print(f"{name:<36} {before:7.2f} → {after:7.2f} ({(after / before - 1):+.1%})")


if __name__ == "__main__":
    main()
