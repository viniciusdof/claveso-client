#!/usr/bin/env python3
import os
import struct
import sys
import zlib


def predict(a, b, c):
    p = a + b - c
    pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
    return a if pa <= pb and pa <= pc else (b if pb <= pc else c)


def png_to_dib(path):
    with open(path, "rb") as f:
        data = f.read()
    pos, idat = 8, bytearray()
    w = h = bd = ct = 0
    while pos < len(data):
        length, kind = struct.unpack(">I4s", data[pos : pos + 8])
        chunk = data[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if kind == b"IHDR":
            w, h, bd, ct = struct.unpack(">IIBB", chunk[:10])
        elif kind == b"IDAT":
            idat.extend(chunk)
    assert bd == 8 and ct == 6, f"expected 8-bit RGBA PNG, got {bd}/{ct}"
    raw = zlib.decompress(bytes(idat))
    stride = w * 4
    rows, prev = [], bytearray(stride)
    idx = 0
    for _ in range(h):
        flt = raw[idx]
        idx += 1
        cur = bytearray(raw[idx : idx + stride])
        idx += stride
        for i in range(stride):
            a = cur[i - 4] if i >= 4 else 0
            b = prev[i]
            c = prev[i - 4] if i >= 4 else 0
            if flt == 1:
                cur[i] = (cur[i] + a) & 0xFF
            elif flt == 2:
                cur[i] = (cur[i] + b) & 0xFF
            elif flt == 3:
                cur[i] = (cur[i] + ((a + b) >> 1)) & 0xFF
            elif flt == 4:
                cur[i] = (cur[i] + predict(a, b, c)) & 0xFF
        rows.append(cur)
        prev = cur
    bgra = bytearray()
    and_stride = ((w + 31) // 32) * 4
    and_mask = bytearray()
    for row in reversed(rows):
        mask_row = bytearray(and_stride)
        for x in range(w):
            r, g, b, a = row[x * 4 : x * 4 + 4]
            bgra.extend((b, g, r, a))
            if a == 0:
                mask_row[x // 8] |= 1 << (7 - (x % 8))
        and_mask.extend(mask_row)
    header = struct.pack(
        "<IIIHHIIIIII",
        40,
        w,
        h * 2,
        1,
        32,
        0,
        len(bgra) + len(and_mask),
        0,
        0,
        0,
        0,
    )
    return w, h, header + bgra + and_mask


def main():
    tmp, out = sys.argv[1], sys.argv[2]
    frames = [
        png_to_dib(os.path.join(tmp, f"ico_{size}.png"))
        for size in (16, 32, 48, 64, 128)
    ]
    with open(os.path.join(tmp, "ico_256.png"), "rb") as f:
        frames.append((256, 256, f.read()))
    offset = 6 + 16 * len(frames)
    ico = bytearray(struct.pack("<HHH", 0, 1, len(frames)))
    for w, h, blob in frames:
        ico.extend(
            struct.pack(
                "<BBBBHHII",
                0 if w >= 256 else w,
                0 if h >= 256 else h,
                0,
                0,
                1,
                32,
                len(blob),
                offset,
            )
        )
        offset += len(blob)
    for _, _, blob in frames:
        ico.extend(blob)
    with open(out, "wb") as f:
        f.write(ico)


if __name__ == "__main__":
    main()
