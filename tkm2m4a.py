#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
全民K歌 .tkm -> 标准 M4A/AAC 转换工具。

分析来源（全民K歌 10.5.38.278, arm64-v8a）：
  Java: com/tencent/karaoke/decodesdk/M4aDecoder.init(String)
        -> native_init(path, false, false, null)
  So  : libm4adec.so
        - 0xCDA4 / 0xD060 : M4aDecoder_F::init，文件名以 ".tkm" 结尾时，
          给 mp4ff 的 read callback 挂上位置相关的字节异或解密器。
        - 0xC8B0         : read_callback，fread 后按绝对文件偏移逐字节解密。
        - 0x51090        : 256 字节密钥表 byte_51090。

解密公式（对每个绝对文件偏移 pos）：
    p = pos if pos < 0x8000 else pos % 0x7FFF
    key = byte_51090[(p * p + 80923) & 0xFF]      # 80923 = 0x13C1B
    plain[pos] = cipher[pos] ^ key

.tkm 本身就是整文件被上述流异或后的 MP4/M4A（AAC）容器；
本工具做逐字节异或还原，输出可直接播放的 .m4a。解密是自反操作，
同一函数配合 --encrypt 也可把 m4a 重新封装成 tkm（用于测试）。

文件名是下载时生成的随机 ID，真实歌名/歌手写在 M4A 的 iTunes 元数据里：
moov/udta/meta/ilst 下的 ©nam（标题）与 ©ART（歌手）。加 --rename 可按
"{artist} - {title}" 自动重命名；--rename-only 可只重命名已转换的文件。

注意：另一条带密钥的路径（M4aDecoder.init(..., boolean useRc4, byte[] key) /
Rc4Decrypt）使用 RC4，不适用于普通下载得到、无伴随 key 的 .tkm；
本工具针对 APK 中默认 .tkm 读取逻辑。
"""

from __future__ import annotations

import argparse
import os
import re
import struct
import sys
from pathlib import Path

# libm4adec.so @ 0x51090, 256 bytes (byte_51090)
KEY_TABLE = bytes.fromhex(
    "77483273def2c0c895ec30b251c3e1a09ee69dcffa7f14d1ceb8dcc34a6793d628c29170ca8da2a4f0"
    "0861907e6fa2e0ebae3eb667c792f491b5f66c5e8440f7f31b027fd5ab418928f425cc5211ad4368a6"
    "418b84b5ff2c924a26d8476a7c9561cce6cbbb3f47588975c375a1d9afcc087317dcaa9aa21641d8a2"
    "06c68bfc66349fcf1823a00a74e72b277092e9af37e68ca7bc62659cc208c988b3f343ac742c0fd4af"
    "a1c30164954e489ff43578957a39d66aa06d40e84fa8ef111df31b3f3f07dd6f5b193019fbef0e37f"
    "00ecd1649fe5347131abda4f14019600eed6809065f4dcf3d1afe2077e4d9daf9a42b761c71db00bc"
    "fd0c6ca547f7f600794a11"
)
assert len(KEY_TABLE) == 256

CHUNK = 1 << 20


def tkm_key(pos: int) -> int:
    """返回该绝对文件偏移对应的异或密钥字节。"""
    if pos >= 0x8000:
        pos = pos % 0x7FFF
    return KEY_TABLE[((pos * pos + 80923) & 0xFF)]


def transform_range(data: bytearray, start: int) -> None:
    """原地异或（加密/解密相同），start 为这段数据在文件中的绝对偏移。"""
    table = KEY_TABLE
    for i in range(len(data)):
        pos = start + i
        if pos >= 0x8000:
            pos %= 0x7FFF
        data[i] ^= table[(pos * pos + 80923) & 0xFF]


def convert(src: Path, dst: Path, force: bool = False, verbose: bool = True) -> None:
    if not src.is_file():
        raise FileNotFoundError(src)
    if dst.exists() and not force:
        raise FileExistsError(f"输出文件已存在：{dst}（加 --force 覆盖）")
    dst.parent.mkdir(parents=True, exist_ok=True)

    total = src.stat().st_size
    offset = 0
    tmp = dst.with_name(dst.name + ".part")
    try:
        with src.open("rb") as fi, tmp.open("wb") as fo:
            while True:
                chunk = bytearray(fi.read(CHUNK))
                if not chunk:
                    break
                transform_range(chunk, offset)
                fo.write(chunk)
                offset += len(chunk)
        os.replace(tmp, dst)
    finally:
        if tmp.exists():
            tmp.unlink()

    if verbose:
        print(f"[OK] {src} -> {dst} ({offset} bytes)")


def default_output(src: Path) -> Path:
    if src.suffix.lower() == ".tkm":
        return src.with_suffix(".m4a")
    return src.with_name(src.name + ".m4a")


def check_mp4(path: Path) -> tuple[bool, str]:
    """做轻量容器校验：解析文件头 box，确认 ISO-BMFF 结构。"""
    try:
        with path.open("rb") as f:
            head = f.read(64)
            size, box_type = struct.unpack(">I4s", head[:8])
            if size == 1:
                size = struct.unpack(">Q", head[8:16])[0]
            btype = box_type.decode("latin1", "replace")
            if btype != "ftyp":
                return False, f"首个 box 不是 ftyp，而是 {btype!r}"
            if size < 8 or size > 4096:
                return False, f"ftyp box 长度异常：{size}"
            rest = f.read(min(1 << 20, max(0, path.stat().st_size - 64)))
            has_moov = b"moov" in rest or b"moov" in head
            if not has_moov:
                return False, "前 1MiB 未发现 moov box（可能文件不完整）"
            return True, f"ftyp({size} bytes) + moov 均在，疑似有效 M4A/MP4"
    except Exception as exc:  # noqa: BLE001
        return False, f"读取失败：{exc}"


def _iter_boxes(data: bytes, start: int, end: int):
    """遍历 ISO-BMFF box，产出 (type, payload_start, box_end)。"""
    pos = start
    while pos + 8 <= end:
        size, box_type = struct.unpack(">I4s", data[pos:pos + 8])
        header = 8
        if size == 1:
            size = struct.unpack(">Q", data[pos + 8:pos + 16])[0]
            header = 16
        elif size == 0:
            size = end - pos
        if size < header or pos + size > end:
            return
        yield box_type.decode("latin1"), pos + header, pos + size
        pos += size


def _collect_text(data: bytes, start: int, end: int) -> str:
    for box_type, s, e in _iter_boxes(data, start, end):
        if box_type == "data" and e - s >= 8:
            return data[s + 8:e].decode("utf-8", "replace").strip()
        found = _collect_text(data, s, e)
        if found:
            return found
    return ""


def read_m4a_tags(path: Path) -> dict[str, str]:
    """读取 M4A 中的 iTunes ilst 标签（标题、歌手、专辑）。"""
    data = path.read_bytes()
    tags: dict[str, str] = {}
    for typ, moov_start, moov_end in _iter_boxes(data, 0, len(data)):
        if typ != "moov":
            continue
        for typ2, s2, e2 in _iter_boxes(data, moov_start, moov_end):
            if typ2 != "udta":
                continue
            for typ3, s3, e3 in _iter_boxes(data, s2, e2):
                if typ3 != "meta" or e3 - s3 < 4:
                    continue
                for typ4, s4, e4 in _iter_boxes(data, s3 + 4, e3):
                    if typ4 != "ilst":
                        continue
                    for atom, sa, ea in _iter_boxes(data, s4, e4):
                        value = _collect_text(data, sa, ea)
                        if value:
                            tags[atom] = value
    return tags


def safe_name(value: str) -> str:
    """清理文件名中的非法字符与首尾空白。"""
    value = re.sub(r'[\\/:*?"<>|\x00-\x1f]', "_", value).strip(" .")
    return value or "unnamed"


def describe_audio(path: Path) -> None:
    """打印音频时长与内嵌标签，不写文件。.tkm 会先在内存中解密。"""
    data = bytearray(path.read_bytes())
    if path.suffix.lower() == ".tkm":
        transform_range(data, 0)
    raw = bytes(data)
    tags = read_m4a_tags(path) if path.suffix.lower() != ".tkm" else {}
    if path.suffix.lower() == ".tkm":
        tmp_tags: dict[str, str] = {}
        for typ, s, e in _iter_boxes(raw, 0, len(raw)):
            if typ != "moov":
                continue
            for t2, s2, e2 in _iter_boxes(raw, s, e):
                if t2 != "udta":
                    continue
                for t3, s3, e3 in _iter_boxes(raw, s2, e2):
                    if t3 != "meta" or e3 - s3 < 4:
                        continue
                    for t4, s4, e4 in _iter_boxes(raw, s3 + 4, e3):
                        if t4 == "ilst":
                            for atom, sa, ea in _iter_boxes(raw, s4, e4):
                                val = _collect_text(raw, sa, ea)
                                if val:
                                    tmp_tags[atom] = val
        tags = tmp_tags

    duration = None
    for typ, s, e in _iter_boxes(raw, 0, len(raw)):
        if typ != "moov":
            continue
        for t2, s2, e2 in _iter_boxes(raw, s, e):
            if t2 == "mvhd" and e2 - s2 >= 32:
                if raw[s2] == 0:
                    ts, dur = struct.unpack(">II", raw[s2 + 12:s2 + 20])
                else:
                    ts, dur = struct.unpack(">IQ", raw[s2 + 20:s2 + 32])
                duration = round(dur / ts, 2) if ts else None
                break
    title = tags.get("\xa9nam", "未知")
    artist = tags.get("\xa9ART", "未知")
    print(
        f"{path.name}: {artist} - {title} | "
        f"{duration if duration is not None else '未知'} 秒 | {len(raw)} bytes"
    )


def rename_by_tags(path: Path, template: str, force: bool = False,
                   verbose: bool = True) -> Path:
    """根据内嵌元数据重命名音频文件，返回最终路径。"""
    tags = read_m4a_tags(path)
    mapping = {
        "title": tags.get("\xa9nam", ""),
        "artist": tags.get("\xa9ART", ""),
        "album": tags.get("\xa9alb", ""),
    }
    if not mapping["title"] and not mapping["artist"]:
        if verbose:
            print(f"  [跳过重命名] {path.name}：未发现 ©nam/©ART 标签")
        return path

    name = template
    for key, value in mapping.items():
        name = name.replace("{" + key + "}", safe_name(value) if value else "未知")
    name = safe_name(name)
    target = path.with_name(name + path.suffix)

    if target == path:
        return path
    if target.exists():
        if force:
            target.unlink()
        else:
            seq = 2
            while True:
                candidate = path.with_name(f"{name} ({seq}){path.suffix}")
                if not candidate.exists():
                    target = candidate
                    break
                seq += 1

    path.rename(target)
    if verbose:
        print(f"  [重命名] {path.name} -> {target.name}")
    return target


def selftest() -> int:
    """构造一个带合法 ftyp/moov box 的假 m4a，加解密往返验证。"""
    ftyp = struct.pack(">I4s4sII", 20, b"ftyp", b"M4A ", 0, 0)
    moov = struct.pack(">I4s", 8, b"moov")
    mdat = struct.pack(">I4s", 12, b"mdat") + b"\x00\x01\x02\x03"
    plain = bytearray(ftyp + moov + mdat)
    # 拉长到超过 0x8000，覆盖位置回绕分支
    plain += bytes((i * 7) & 0xFF for i in range(0x8100 - len(plain)))

    enc = bytearray(plain)
    transform_range(enc, 0)
    dec = bytearray(enc)
    transform_range(dec, 0)
    if bytes(dec) != bytes(plain):
        print("[FAIL] 加解密往返不一致")
        return 1
    if enc[:4] == plain[:4]:
        print("[FAIL] 加密后文件头未被改变")
        return 1
    print(f"[PASS] 往返一致，{len(plain)} 字节；密钥表 SHA 片段 {KEY_TABLE[:8].hex()}")
    return 0


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(
        description="全民K歌 .tkm 转换为标准 M4A（位置相关异或流解密）"
    )
    ap.add_argument("inputs", nargs="*", type=Path, help=".tkm 文件（可多个）")
    ap.add_argument("-o", "--output", type=Path, help="输出路径（仅单输入有效）")
    ap.add_argument("-e", "--encrypt", action="store_true", help="反向操作：m4a -> tkm")
    ap.add_argument("-f", "--force", action="store_true", help="覆盖已存在的输出文件")
    ap.add_argument("-q", "--quiet", action="store_true")
    ap.add_argument("--check", action="store_true", help="转换后校验 ISO-BMFF 头")
    ap.add_argument("--info", action="store_true",
                    help="只查看时长与内嵌歌名/歌手，不转换文件")
    ap.add_argument("--rename", action="store_true",
                    help="按内嵌 ©nam/©ART 标签重命名输出文件")
    ap.add_argument("--rename-only", action="store_true",
                    help="不转换，只按内嵌标签重命名现有 m4a")
    ap.add_argument("--name-template", default="{artist} - {title}",
                    help="重命名模板，可用 {title}/{artist}/{album}，默认 \"{artist} - {title}\"")
    ap.add_argument("--selftest", action="store_true", help="运行内置往返自检")
    args = ap.parse_args(argv)

    if args.selftest:
        return selftest()
    if not args.inputs:
        ap.error("请提供至少一个输入文件（或用 --selftest）")
    if args.output and len(args.inputs) > 1:
        ap.error("--output 只能与单个输入文件一起使用")

    if args.info:
        for src in args.inputs:
            try:
                describe_audio(src)
            except Exception as exc:  # noqa: BLE001
                print(f"[ERROR] {src}: {exc}", file=sys.stderr)
        return 0

    rc = 0
    for src in args.inputs:
        dst = args.output if args.output and len(args.inputs) == 1 else (
            default_output(src) if not args.encrypt
            else src.with_name(src.stem + ".tkm")
        )
        try:
            if not args.rename_only:
                convert(src, dst, force=args.force, verbose=not args.quiet)
            else:
                dst = src

            if (args.rename or args.rename_only) and not args.encrypt:
                dst = rename_by_tags(
                    dst, args.name_template, force=args.force, verbose=not args.quiet
                )

            if args.check and not args.encrypt:
                ok, msg = check_mp4(dst)
                print(("  [校验通过] " if ok else "  [校验警告] ") + msg)
                if not ok:
                    rc = 2
        except Exception as exc:  # noqa: BLE001
            print(f"[ERROR] {src}: {exc}", file=sys.stderr)
            rc = 1
    return rc


if __name__ == "__main__":
    raise SystemExit(main())
