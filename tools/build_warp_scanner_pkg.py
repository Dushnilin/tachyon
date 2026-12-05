#!/usr/bin/env python3
"""Build optional OpenWrt .ipk (opkg) and .apk (apk-tools) packages for tachyon-warp-scanner.

Packages a pre-built WarpScout CLI binary as `/usr/bin/tachyon-warp-scanner` without
linking any GPL-3.0 code into the GPL-2.0-only `tachyon` binary. Uses Python stdlib only.
"""

import argparse
import gzip
import hashlib
import io
import os
import re
import tarfile
import time


LICENSE_NOTICE = """tachyon-warp-scanner packaging notice
=====================================

This optional companion CLI package distributes WarpScout
(https://github.com/vernette/warpscout), licensed under the MIT License,
together with third-party Go module dependencies listed upstream including
github.com/txthinking/socks5 (GNU General Public License v3.0).

`tachyon` invokes `/usr/bin/tachyon-warp-scanner` exclusively as an optional,
independent external process over CLI arguments and JSON stdout; the `tachyon`
binary (GPL-2.0-only) does not link against WarpScout or its dependencies.
"""


def _gzip_bytes(raw: bytes, mtime: int = 0) -> bytes:
    buf = io.BytesIO()
    with gzip.GzipFile(filename="", mode="wb", fileobj=buf, compresslevel=9, mtime=mtime) as gz:
        gz.write(raw)
    return buf.getvalue()


def _strip_tar_eof(tar_bytes: bytes) -> bytes:
    end = len(tar_bytes)
    while end >= 512 and tar_bytes[end - 512 : end] == b"\x00" * 512:
        end -= 512
    return tar_bytes[:end]


def _make_pax_record(key: str, value: str) -> bytes:
    body = f" {key}={value}\n".encode("utf-8")
    length = len(body) + 3
    while True:
        rec = f"{length}{body.decode('utf-8')}".encode("utf-8")
        if len(rec) == length:
            return rec
        length = len(rec)


def _add_ustar_dir(tf: tarfile.TarFile, name: str, mtime: int) -> None:
    ti = tarfile.TarInfo(name=name)
    ti.type = tarfile.DIRTYPE
    ti.mode = 0o755
    ti.mtime = mtime
    ti.uid = ti.gid = 0
    ti.uname = ti.gname = "root"
    tf.addfile(ti)


def _add_ustar_file(tf: tarfile.TarFile, name: str, content: bytes, mode: int, mtime: int) -> None:
    ti = tarfile.TarInfo(name=name)
    ti.type = tarfile.REGTYPE
    ti.size = len(content)
    ti.mode = mode
    ti.mtime = mtime
    ti.uid = ti.gid = 0
    ti.uname = ti.gname = "root"
    tf.addfile(ti, io.BytesIO(content))


def _add_apk_tar_entry(
    tf: tarfile.TarFile,
    name: str,
    data: bytes | None,
    mode: int,
    is_dir: bool = False,
    mtime: int = 0,
) -> None:
    if not is_dir and data is not None:
        sha1_hex = hashlib.sha1(data).hexdigest()
        pax_bytes = _make_pax_record("APK-TOOLS.checksum.SHA1", sha1_hex)
        pax_info = tarfile.TarInfo(name=f"PaxHeader/{os.path.basename(name)}")
        pax_info.type = tarfile.XHDTYPE
        pax_info.size = len(pax_bytes)
        pax_info.mtime = mtime
        pax_info.mode = 0o644
        pax_info.uid = 0
        pax_info.gid = 0
        pax_info.uname = "root"
        pax_info.gname = "root"
        tf.addfile(pax_info, io.BytesIO(pax_bytes))

    ti = tarfile.TarInfo(name=name)
    ti.mtime = mtime
    ti.mode = mode
    ti.uid = 0
    ti.gid = 0
    ti.uname = "root"
    ti.gname = "root"
    if is_dir:
        ti.type = tarfile.DIRTYPE
        ti.size = 0
        tf.addfile(ti)
    else:
        assert data is not None
        ti.type = tarfile.REGTYPE
        ti.size = len(data)
        tf.addfile(ti, io.BytesIO(data))


def _format_ipk_version(ver_clean: str) -> str:
    base_only = ver_clean.split("+", 1)[0].strip()
    if "-" in base_only:
        base, pre = base_only.split("-", 1)
        if pre.strip():
            return f"{base}~{pre.strip()}-1"
    return f"{base_only}-1"


def _format_apk_version(ver_clean: str) -> str:
    base_only = ver_clean.split("+", 1)[0].strip()
    if "-" not in base_only:
        return f"{base_only}-r1"
    base, pre = base_only.split("-", 1)
    m = re.fullmatch(r"(alpha|beta|pre|rc)[._-]?([0-9]+)?", pre.strip().lower())
    if m:
        kind, num = m.group(1), m.group(2) or "0"
        return f"{base}_{kind}{num}-r1"
    num_m = re.search(r"([0-9]+)", pre)
    num = num_m.group(1) if num_m else "0"
    return f"{base}_pre{num}-r1"


def build_ipk(
    out_path: str,
    ver_clean: str,
    arch_label: str,
    files: list[tuple[str, bytes, int]],
    dirs: list[str],
    installed_size: int,
    mtime: int,
) -> None:
    data_buf = io.BytesIO()
    with tarfile.open(fileobj=data_buf, mode="w", format=tarfile.USTAR_FORMAT) as tf:
        for d in dirs:
            _add_ustar_dir(tf, f"./{d}", mtime)
        for rel_path, content, mode in files:
            _add_ustar_file(tf, f"./{rel_path}", content, mode, mtime)
    data_tar_gz = _gzip_bytes(data_buf.getvalue(), mtime)

    control_text = (
        f"Package: tachyon-warp-scanner\n"
        f"Version: {_format_ipk_version(ver_clean)}\n"
        f"Section: net\n"
        f"Category: Network\n"
        f"Maintainer: Tachyon Project\n"
        f"Architecture: {arch_label}\n"
        f"License: MIT AND GPL-3.0-or-later\n"
        f"Installed-Size: {installed_size}\n"
        f"Description: Optional external Cloudflare WARP endpoint scanner accelerator (WarpScout) for Tachyon 2.0\n"
    ).encode("utf-8")

    ctrl_buf = io.BytesIO()
    with tarfile.open(fileobj=ctrl_buf, mode="w", format=tarfile.USTAR_FORMAT) as tf:
        _add_ustar_file(tf, "./control", control_text, 0o644, mtime)
    control_tar_gz = _gzip_bytes(ctrl_buf.getvalue(), mtime)

    ipk_buf = io.BytesIO()
    with tarfile.open(fileobj=ipk_buf, mode="w", format=tarfile.USTAR_FORMAT) as tf:
        for path, content in (
            ("./debian-binary", b"2.0\n"),
            ("./control.tar.gz", control_tar_gz),
            ("./data.tar.gz", data_tar_gz),
        ):
            _add_ustar_file(tf, path, content, 0o644, mtime)

    with open(out_path, "wb") as f:
        f.write(_gzip_bytes(ipk_buf.getvalue(), mtime))


def build_apk(
    out_path: str,
    ver_clean: str,
    arch_label: str,
    files: list[tuple[str, bytes, int]],
    dirs: list[str],
    installed_size: int,
    mtime: int,
) -> None:
    data_buf = io.BytesIO()
    with tarfile.open(fileobj=data_buf, mode="w", format=tarfile.USTAR_FORMAT) as tf:
        for d in dirs:
            _add_apk_tar_entry(tf, d, None, 0o755, is_dir=True, mtime=mtime)
        for rel_path, content, mode in files:
            _add_apk_tar_entry(tf, rel_path, content, mode, is_dir=False, mtime=mtime)

    data_tar_gz = _gzip_bytes(data_buf.getvalue(), mtime)
    data_hash = hashlib.sha256(data_tar_gz).hexdigest()

    pkginfo = (
        f"# Generated by build_warp_scanner_pkg.py\n"
        f"pkgname = tachyon-warp-scanner\n"
        f"pkgver = {_format_apk_version(ver_clean)}\n"
        f"pkgdesc = Optional external Cloudflare WARP endpoint scanner accelerator (WarpScout) for Tachyon 2.0\n"
        f"url = https://github.com/vernette/warpscout\n"
        f"builddate = {mtime}\n"
        f"packager = Tachyon Project\n"
        f"size = {installed_size}\n"
        f"arch = {arch_label}\n"
        f"license = MIT AND GPL-3.0-or-later\n"
        f"datahash = {data_hash}\n"
    ).encode("utf-8")

    ctrl_buf = io.BytesIO()
    with tarfile.open(fileobj=ctrl_buf, mode="w", format=tarfile.USTAR_FORMAT) as tf:
        _add_apk_tar_entry(tf, ".PKGINFO", pkginfo, 0o644, is_dir=False, mtime=mtime)

    ctrl_raw = _strip_tar_eof(ctrl_buf.getvalue())
    control_tar_gz = _gzip_bytes(ctrl_raw, mtime)

    with open(out_path, "wb") as f:
        f.write(control_tar_gz)
        f.write(data_tar_gz)


def main() -> None:
    ap = argparse.ArgumentParser(description="Build OpenWrt .ipk/.apk package for tachyon-warp-scanner")
    ap.add_argument("--binary", required=True, help="Path to target Linux warpscout / tachyon-warp-scanner ELF binary")
    ap.add_argument("--version", required=True, help="Package version (e.g. 0.18.0)")
    ap.add_argument("--arch", required=True, help="OpenWrt architecture (e.g. aarch64_generic, x86_64)")
    ap.add_argument("--out-dir", required=True, help="Output directory for packages")
    ap.add_argument("--format", default="both", choices=["ipk", "apk", "both"], help="Output package format")
    args = ap.parse_args()

    ver_clean = args.version.lstrip("vV")
    mtime = int(os.environ.get("SOURCE_DATE_EPOCH", int(time.time())))

    with open(args.binary, "rb") as f:
        bin_bytes = f.read()
    if len(bin_bytes) < 16 or bin_bytes[:4] != b"\x7fELF":
        ap.error(f"{args.binary} does not appear to be an ELF executable")

    dirs = [
        "usr",
        "usr/bin",
        "usr/share",
        "usr/share/doc",
        "usr/share/doc/tachyon-warp-scanner",
    ]
    files = [
        ("usr/bin/tachyon-warp-scanner", bin_bytes, 0o755),
        ("usr/share/doc/tachyon-warp-scanner/LICENSES.txt", LICENSE_NOTICE.encode("utf-8"), 0o644),
    ]
    installed_size = sum(len(c) for _, c, _ in files)
    os.makedirs(args.out_dir, exist_ok=True)

    built = []
    if args.format in ("ipk", "both"):
        ipk_path = os.path.join(args.out_dir, f"tachyon-warp-scanner_{ver_clean}_{args.arch}.ipk")
        build_ipk(ipk_path, ver_clean, args.arch, files, dirs, installed_size, mtime)
        built.append((ipk_path, os.path.getsize(ipk_path)))
    if args.format in ("apk", "both"):
        apk_path = os.path.join(args.out_dir, f"tachyon-warp-scanner_{ver_clean}_{args.arch}.apk")
        build_apk(apk_path, ver_clean, args.arch, files, dirs, installed_size, mtime)
        built.append((apk_path, os.path.getsize(apk_path)))

    for p, sz in built:
        print(f"Built {p} ({sz} bytes)")


if __name__ == "__main__":
    main()
