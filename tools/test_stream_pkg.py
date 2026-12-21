#!/usr/bin/env python3
"""Offline tests for tachyon-stream OpenWrt and Entware packaging + init scripts."""

from __future__ import annotations

import hashlib
import io
import json
import os
import subprocess
import sys
import tarfile
import tempfile
import unittest

TOOLS_DIR = os.path.dirname(os.path.abspath(__file__))
REPO_ROOT = os.path.dirname(TOOLS_DIR)
if TOOLS_DIR not in sys.path:
    sys.path.insert(0, TOOLS_DIR)

import build_stream_pkg  # noqa: E402
import test_openwrt_pkg  # noqa: E402


class StreamPackageTests(unittest.TestCase):
    def test_init_scripts_are_lf_and_posix_valid(self) -> None:
        for rel in ("openwrt/tachyon-stream.init", "entware/S98tachyon-stream"):
            full = os.path.join(REPO_ROOT, rel)
            self.assertTrue(os.path.isfile(full), f"missing {rel}")
            with open(full, "rb") as f:
                raw = f.read()
            self.assertNotIn(b"\r", raw, f"CR found in {rel}")
            proc = subprocess.run(
                ["sh", "-n", full],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(proc.returncode, 0, f"sh -n failed for {rel}: {proc.stderr}")
        with open(os.path.join(REPO_ROOT, "openwrt", "tachyon-stream.init"), "r", encoding="utf-8") as f:
            init_text = f.read()
        self.assertIn("procd_set_param respawn 300 5 0", init_text)
        self.assertIn("procd_set_param term_timeout 15", init_text)

    def test_stream_pkg_deterministic_ipk_apk_and_entware(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            bin_path = os.path.join(tmp, "tachyon-stream")
            elf_bytes = (
                test_openwrt_pkg.elf_header(1, 1, 8)
                + b"tachyon-stream-elf-payload-0123456789"
            )
            with open(bin_path, "wb") as f:
                f.write(elf_bytes)

            ipk_1 = os.path.join(tmp, "s1.ipk")
            apk_1 = os.path.join(tmp, "s1.apk")
            ent_1 = os.path.join(tmp, "s1.tar.gz")
            man_1 = os.path.join(tmp, "manifest.json")

            ipk_2 = os.path.join(tmp, "s2.ipk")
            apk_2 = os.path.join(tmp, "s2.apk")
            ent_2 = os.path.join(tmp, "s2.tar.gz")

            env = os.environ.copy()
            env["SOURCE_DATE_EPOCH"] = "1700000000"

            common = [
                sys.executable,
                os.path.join(TOOLS_DIR, "build_stream_pkg.py"),
                "--version",
                "0.1.0",
                "--arch",
                "mipsel_24kc",
                "--target-triple",
                "mipsel-unknown-linux-musl",
                "--bin",
                bin_path,
                "--init",
                os.path.join(REPO_ROOT, "openwrt", "tachyon-stream.init"),
                "--entware-init",
                os.path.join(REPO_ROOT, "entware", "S98tachyon-stream"),
            ]

            r1 = subprocess.run(
                common
                + [
                    "--out-ipk",
                    ipk_1,
                    "--out-apk",
                    apk_1,
                    "--out-entware",
                    ent_1,
                    "--out-manifest",
                    man_1,
                ],
                env=env,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(r1.returncode, 0, r1.stderr)

            r2 = subprocess.run(
                common + ["--out-ipk", ipk_2, "--out-apk", apk_2, "--out-entware", ent_2],
                env=env,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(r2.returncode, 0, r2.stderr)

            for a, b in ((ipk_1, ipk_2), (apk_1, apk_2), (ent_1, ent_2)):
                with open(a, "rb") as fa, open(b, "rb") as fb:
                    self.assertEqual(fa.read(), fb.read(), f"non-deterministic build: {a}")

            with open(man_1, "r", encoding="utf-8") as mf:
                manifest = json.load(mf)
            self.assertEqual(manifest["package"], "tachyon-stream")
            self.assertEqual(manifest["arch"], "mipsel_24kc")
            self.assertEqual(
                manifest["binary_sha256"], hashlib.sha256(elf_bytes).hexdigest()
            )
            with open(ipk_1, "rb") as f:
                self.assertEqual(
                    manifest["artifacts"]["ipk"]["sha256"],
                    hashlib.sha256(f.read()).hexdigest(),
                )

            with tarfile.open(ipk_1, "r:gz") as outer:
                names = set(outer.getnames())
                self.assertTrue({"./debian-binary", "./control.tar.gz", "./data.tar.gz"} <= names)
                ctrl_bytes = outer.extractfile("./control.tar.gz").read()
                data_bytes = outer.extractfile("./data.tar.gz").read()
            with tarfile.open(fileobj=io.BytesIO(ctrl_bytes), mode="r:gz") as ctf:
                ctrl_text = ctf.extractfile("./control").read().decode("utf-8")
                self.assertIn("Package: tachyon-stream", ctrl_text)
            with tarfile.open(fileobj=io.BytesIO(data_bytes), mode="r:gz") as dtf:
                d_names = set(dtf.getnames())
                self.assertIn("./usr/bin/tachyon-stream", d_names)
                self.assertIn("./etc/init.d/tachyon-stream", d_names)

            with tarfile.open(ent_1, "r:gz") as etf:
                e_names = set(etf.getnames())
                self.assertIn("opt/bin/tachyon-stream", e_names)
                self.assertIn("opt/etc/init.d/S98tachyon-stream", e_names)

    def test_stream_pkg_rejects_mismatched_arch(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            bin_path = os.path.join(tmp, "tachyon-stream")
            with open(bin_path, "wb") as f:
                f.write(test_openwrt_pkg.elf_header(2, 1, 183))  # aarch64
            proc = subprocess.run(
                [
                    sys.executable,
                    os.path.join(TOOLS_DIR, "build_stream_pkg.py"),
                    "--version",
                    "0.1.0",
                    "--arch",
                    "mipsel_24kc",
                    "--bin",
                    bin_path,
                    "--out-ipk",
                    os.path.join(tmp, "bad.ipk"),
                ],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertNotEqual(proc.returncode, 0)
            self.assertTrue(bool(build_stream_pkg.PKG_NAME))


if __name__ == "__main__":
    unittest.main()
