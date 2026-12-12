"""Datavideo SE-650 10-bit .pic / .mini image codec & pure 10-bit signal analyzer.

Binary formats match SwitcherImageImEx_v0.9.7.6 (FUN_00436090, FUN_00437550,
FUN_00437aa0, FUN_00437b10, FUN_00437d00, FUN_00437e30, FUN_004383f0):
  - .mini: 96x54x4 bytes (20,736 bytes) BGRA/RGB32 [B, G, R, 0].
  - .pic : 20-byte header (<5I: version=1, standard_id, flags, 0, 0) + payload:
      * std 0/1 (1920x1080): 1080 field-interlaced rows (0::2 then 1::2),
        each row = 3840 10-bit UYVY samples packed 3-per-uint32_le (5120 bytes/row).
      * std 2/3 (1280x720): 720 progressive rows of 2560 uint16_le UYVY samples.
      * std 4/5 (720x576 / 720x480): SD fallback support.
"""

from __future__ import annotations

import io
import struct
from typing import Any

import numpy as np
from PIL import Image

MINI_WIDTH = 96
MINI_HEIGHT = 54
MINI_BYTES = MINI_WIDTH * MINI_HEIGHT * 4  # 20,736 bytes
PIC_HEADER_SIZE = 20

STANDARD_DIMS: dict[int, tuple[int, int]] = {
    0: (1920, 1080),
    1: (1920, 1080),
    2: (1280, 720),
    3: (1280, 720),
    4: (720, 576),
    5: (720, 480),
}


def decode_mini_to_png(raw: bytes) -> bytes:
    """Decode a 20,736-byte .mini RGB32 thumbnail to PNG bytes."""
    if len(raw) != MINI_BYTES:
        raise ValueError(f"Expected {MINI_BYTES} bytes for .mini, got {len(raw)}")
    arr = np.frombuffer(raw, dtype=np.uint8).reshape((MINI_HEIGHT, MINI_WIDTH, 4))
    rgb = arr[:, :, [2, 1, 0]]  # BGRA -> RGB (alpha byte on SE-650 .mini is 0)
    buf = io.BytesIO()
    Image.fromarray(rgb, mode="RGB").save(buf, format="PNG")
    return buf.getvalue()


def encode_image_to_mini(img: Image.Image) -> bytes:
    """Encode a PIL Image to a 20,736-byte SE-650 .mini (96x54 BGRA/RGB32)."""
    rgb = img.convert("RGB").resize((MINI_WIDTH, MINI_HEIGHT), Image.Resampling.LANCZOS)
    arr = np.asarray(rgb, dtype=np.uint8)
    out = np.zeros((MINI_HEIGHT, MINI_WIDTH, 4), dtype=np.uint8)
    out[:, :, 0] = arr[:, :, 2]  # B
    out[:, :, 1] = arr[:, :, 1]  # G
    out[:, :, 2] = arr[:, :, 0]  # R
    return out.tobytes()


def _resize_canvas(img: Image.Image, target_w: int, target_h: int, mode: str = "fit", keep_alpha: bool = False) -> Image.Image:
    """Resize/crop/pad an image to exact switcher dimensions."""
    base_mode = "RGBA" if keep_alpha else "RGB"
    src = img.convert(base_mode)
    if src.size == (target_w, target_h):
        return src

    if mode == "stretch":
        return src.resize((target_w, target_h), Image.Resampling.LANCZOS)

    sw, sh = src.size
    if mode == "cover":
        scale = max(target_w / sw, target_h / sh)
        nw, nh = max(1, round(sw * scale)), max(1, round(sh * scale))
        resized = src.resize((nw, nh), Image.Resampling.LANCZOS)
        left = (nw - target_w) // 2
        top = (nh - target_h) // 2
        return resized.crop((left, top, left + target_w, top + target_h))

    # Default "fit": letterbox / pillarbox
    scale = min(target_w / sw, target_h / sh)
    nw, nh = max(1, round(sw * scale)), max(1, round(sh * scale))
    resized = src.resize((nw, nh), Image.Resampling.LANCZOS)
    bg = (0, 0, 0, 0) if keep_alpha else (0, 0, 0)
    canvas = Image.new(base_mode, (target_w, target_h), bg)
    canvas.paste(resized, ((target_w - nw) // 2, (target_h - nh) // 2))
    return canvas


def _unpack_1080_uyvy(payload: bytes) -> np.ndarray:
    """Unpack 1080 field-interlaced 3-per-uint32 10-bit UYVY into progressive (1080, 3840) int32."""
    expected = 1080 * 1280 * 4
    if len(payload) < expected:
        raise ValueError(f"1080 .pic payload too short: {len(payload)} < {expected}")
    words = np.frombuffer(payload[:expected], dtype="<u4").reshape((1080, 1280))
    samples = np.empty((1080, 3840), dtype=np.int32)
    samples[:, 0::3] = words & 0x3FF
    samples[:, 1::3] = (words >> 10) & 0x3FF
    samples[:, 2::3] = (words >> 20) & 0x3FF

    prog = np.empty_like(samples)
    prog[0::2, :] = samples[:540, :]
    prog[1::2, :] = samples[540:, :]
    return prog


def unpack_pic_ycbcr(raw: bytes) -> dict[str, Any]:
    """Parse .pic binary and return 10-bit Y/Cb/Cr arrays + metadata."""
    if len(raw) < PIC_HEADER_SIZE:
        raise ValueError(f".pic too short: {len(raw)} bytes")

    version, std_raw, flags, _, _ = struct.unpack_from("<5I", raw, 0)
    standard = 0 if version == 0 else (std_raw & 0xFF)
    if standard not in STANDARD_DIMS:
        raise ValueError(f"Unsupported .pic standard ID: {standard}")

    width, height = STANDARD_DIMS[standard]
    payload = raw[PIC_HEADER_SIZE:]
    has_alpha = bool(flags & 0x02)

    if standard in (0, 1):
        uyvy = _unpack_1080_uyvy(payload)
    elif standard in (2, 3):
        expected = width * height * 2 * 2
        if len(payload) < expected:
            raise ValueError(f"720p .pic payload too short: {len(payload)} < {expected}")
        uyvy = np.frombuffer(payload[:expected], dtype="<u2").astype(np.int32).reshape((height, width * 2)) & 0x3FF
    else:
        # 576i / 480i interlaced 16-bit samples
        expected = width * height * 2 * 2
        if len(payload) < expected:
            raise ValueError(f"SD .pic payload too short: {len(payload)} < {expected}")
        inter = np.frombuffer(payload[:expected], dtype="<u2").astype(np.int32).reshape((height, width * 2)) & 0x3FF
        uyvy = np.empty_like(inter)
        half = height // 2
        uyvy[0::2, :] = inter[:half, :]
        uyvy[1::2, :] = inter[half:, :]

    cb_422 = uyvy[:, 0::4].copy()
    y_even = uyvy[:, 1::4]
    cr_422 = uyvy[:, 2::4].copy()
    y_odd = uyvy[:, 3::4]

    Y = np.empty((height, width), dtype=np.int32)
    Y[:, 0::2] = y_even
    Y[:, 1::2] = y_odd

    alpha = None
    if has_alpha:
        # Decode FUN_00437d00 embedded alpha / chroma multiplexing if present
        alpha = np.full((height, width), 255, dtype=np.uint8)
        cur_a = 1024
        cb_clean = cb_422.copy()
        cr_clean = cr_422.copy()
        prev_was_alpha = False
        for r in range(height):
            for c in range(width // 2):
                cw0 = int(cb_422[r, c])
                cw1 = int(cr_422[r, c])
                if not prev_was_alpha and ((cw0 & 1) or (r == 0 and c == 0)):
                    a0 = min(255, round(((cw0 & 0xFFE) << 1) / 1024.0 * 255.0))
                    a1 = min(255, round(((cw1 & 0xFFE) << 1) / 1024.0 * 255.0))
                    alpha[r, c * 2] = a0
                    alpha[r, c * 2 + 1] = a1
                    cur_a = (a0, a1)
                    cb_clean[r, c] = cb_clean[r, c - 1] if c > 0 else 512
                    cr_clean[r, c] = cr_clean[r, c - 1] if c > 0 else 512
                    prev_was_alpha = True
                else:
                    prev_was_alpha = False
                    if isinstance(cur_a, tuple):
                        alpha[r, c * 2] = cur_a[0]
                        alpha[r, c * 2 + 1] = cur_a[1]
                    cb_clean[r, c] = cw0 & 0xFFE
                    cr_clean[r, c] = cw1 & 0xFFE
        cb_422 = cb_clean
        cr_422 = cr_clean

    # Upsample 4:2:2 Cb/Cr horizontally via linear interpolation on odd pixels (FUN_00436f10)
    Cb = np.empty((height, width), dtype=np.int32)
    Cr = np.empty((height, width), dtype=np.int32)
    Cb[:, 0::2] = cb_422
    Cr[:, 0::2] = cr_422
    Cb[:, 1:-1:2] = (cb_422[:, :-1] + cb_422[:, 1:]) >> 1
    Cr[:, 1:-1:2] = (cr_422[:, :-1] + cr_422[:, 1:]) >> 1
    Cb[:, -1] = cb_422[:, -1]
    Cr[:, -1] = cr_422[:, -1]

    return {
        "version": version,
        "standard": standard,
        "flags": flags,
        "width": width,
        "height": height,
        "has_alpha": has_alpha,
        "Y": Y,
        "Cb": Cb,
        "Cr": Cr,
        "Cb_422": cb_422,
        "Cr_422": cr_422,
        "alpha": alpha,
        "raw_bytes": len(raw),
    }


def decode_pic_to_image(raw: bytes) -> Image.Image:
    """Decode a SE-650 .pic buffer into a PIL RGB/RGBA Image using Rec.709 FUN_00437b10."""
    dec = unpack_pic_ycbcr(raw)
    y = dec["Y"].astype(np.float32) * 0.0009765625 - 0.0625
    cb = dec["Cb"].astype(np.float32) * 0.0009765625 - 0.5
    cr = dec["Cr"].astype(np.float32) * 0.0009765625 - 0.5

    y_term = y * 1.164
    r = np.clip(np.rint((y_term + 1.793 * cr) * 255.0), 0, 255).astype(np.uint8)
    g = np.clip(np.rint((y_term - 0.213 * cb - 0.534 * cr) * 255.0), 0, 255).astype(np.uint8)
    b = np.clip(np.rint((y_term + 2.115 * cb) * 255.0), 0, 255).astype(np.uint8)

    rgb = np.stack([r, g, b], axis=-1)
    if dec["alpha"] is not None:
        rgba = np.dstack([rgb, dec["alpha"]])
        return Image.fromarray(rgba, mode="RGBA")
    return Image.fromarray(rgb, mode="RGB")


def encode_image_to_pic(img: Image.Image, standard: int = 0, resize_mode: str = "fit") -> bytes:
    """Encode a PIL Image into SE-650 10-bit Rec.709 UYVY .pic binary."""
    if standard not in (0, 1, 2, 3):
        raise ValueError(f"Encoding only supports HD standards 0/1 (1080) or 2/3 (720p), got {standard}")

    width, height = STANDARD_DIMS[standard]
    has_alpha = False
    if "A" in img.getbands():
        a_arr = np.asarray(img.getchannel("A"), dtype=np.uint8)
        if np.any(a_arr < 255):
            has_alpha = True

    prepared = _resize_canvas(img, width, height, mode=resize_mode, keep_alpha=has_alpha)
    arr = np.asarray(prepared, dtype=np.float32)
    r = arr[:, :, 0] / 255.0
    g = arr[:, :, 1] / 255.0
    b = arr[:, :, 2] / 255.0

    # Exact FUN_00437aa0 Rec.709 forward matrix -> 10-bit studio swing
    yf = 0.183 * r + 0.614 * g + 0.062 * b
    cbf = -0.101 * r - 0.338 * g + 0.439 * b
    crf = 0.439 * r - 0.399 * g - 0.040 * b

    Y = np.clip(np.rint(yf * 1024.0 + 0.5).astype(np.int32) + 64, 0, 1023)
    Cb_full = np.clip(np.rint(cbf * 1024.0 + 0.5).astype(np.int32) + 512, 0, 1023)
    Cr_full = np.clip(np.rint(crf * 1024.0 + 0.5).astype(np.int32) + 512, 0, 1023)

    # Horizontal 4:2:2 chroma filter on even columns: (prev + 2*cur + next) >> 2
    cb_pad = np.pad(Cb_full, ((0, 0), (1, 1)), mode="edge")
    cr_pad = np.pad(Cr_full, ((0, 0), (1, 1)), mode="edge")
    ev_idx = np.arange(0, width, 2) + 1
    cb_422 = (cb_pad[:, ev_idx - 1] + (cb_pad[:, ev_idx] << 1) + cb_pad[:, ev_idx + 1]) >> 2
    cr_422 = (cr_pad[:, ev_idx - 1] + (cr_pad[:, ev_idx] << 1) + cr_pad[:, ev_idx + 1]) >> 2

    if has_alpha:
        a10 = np.clip(np.rint((arr[:, :, 3] / 255.0) * 1024.0 + 0.5).astype(np.int32), 0, 1023)
        a_even = a10[:, 0::2]
        a_odd = a10[:, 1::2]
        prev_a = -1
        sent_alpha_prev = False
        for row in range(height):
            for col in range(width // 2):
                ae = int(a_even[row, col])
                ao = int(a_odd[row, col])
                changed = (ae != prev_a) or (row == 0 and col == 0)
                if not sent_alpha_prev and changed:
                    cb_422[row, col] = ((ae >> 1) & 0xFFE) | 1
                    cr_422[row, col] = ((ao >> 1) & 0xFFE) | 1
                    prev_a = ae
                    sent_alpha_prev = True
                else:
                    cb_422[row, col] &= 0xFFE
                    cr_422[row, col] &= 0xFFE
                    sent_alpha_prev = False

    uyvy = np.empty((height, width * 2), dtype=np.int32)
    uyvy[:, 0::4] = cb_422 & 0x3FF
    uyvy[:, 1::4] = Y[:, 0::2] & 0x3FF
    uyvy[:, 2::4] = cr_422 & 0x3FF
    uyvy[:, 3::4] = Y[:, 1::2] & 0x3FF

    flags = (1 << 16) | (2 if has_alpha else 0)
    header = struct.pack("<5I", 1, standard, flags, 0, 0)

    if standard in (0, 1):
        # Reorder into Field 0 (even rows) then Field 1 (odd rows), pack 3x10-bit per uint32_le
        inter = np.empty_like(uyvy)
        inter[:540, :] = uyvy[0::2, :]
        inter[540:, :] = uyvy[1::2, :]
        words = (
            inter[:, 0::3].astype(np.uint32)
            | (inter[:, 1::3].astype(np.uint32) << 10)
            | (inter[:, 2::3].astype(np.uint32) << 20)
        )
        return header + words.astype("<u4").tobytes()

    # 720p progressive uint16_le UYVY
    return header + uyvy.astype("<u2").tobytes()


def analyze_pic_10bit(raw: bytes) -> dict[str, Any]:
    """Perform pure 10-bit Y/Cb/Cr calibration analysis on a .pic buffer (no 8-bit loss)."""
    dec = unpack_pic_ycbcr(raw)
    Y = dec["Y"].ravel()
    Cb = dec["Cb_422"].ravel()
    Cr = dec["Cr_422"].ravel()

    y_min = int(Y.min())
    y_max = int(Y.max())
    y_mean = float(Y.mean())
    y_std = float(Y.std())
    p1, p50, p99 = [float(x) for x in np.percentile(Y, [1, 50, 99])]

    def _ire(code: float) -> float:
        return round((code - 64.0) / 876.0 * 100.0, 2)

    y_below = round(float(np.mean(Y < 64) * 100.0), 3)
    y_above = round(float(np.mean(Y > 940) * 100.0), 3)

    cb_mean = float(Cb.mean())
    cr_mean = float(Cr.mean())

    # 256-bin histograms over 10-bit 0..1023 (4 codes per bin)
    hist_y = np.bincount(Y >> 2, minlength=256)[:256].tolist()
    hist_cb = np.bincount(Cb >> 2, minlength=256)[:256].tolist()
    hist_cr = np.bincount(Cr >> 2, minlength=256)[:256].tolist()

    return {
        "version": dec["version"],
        "standard": dec["standard"],
        "flags": dec["flags"],
        "has_alpha": dec["has_alpha"],
        "width": dec["width"],
        "height": dec["height"],
        "raw_bytes": dec["raw_bytes"],
        "y": {
            "min": y_min,
            "max": y_max,
            "mean": round(y_mean, 2),
            "std": round(y_std, 2),
            "p1": round(p1, 1),
            "p50": round(p50, 1),
            "p99": round(p99, 1),
            "ire_min": _ire(y_min),
            "ire_max": _ire(y_max),
            "ire_mean": _ire(y_mean),
            "below_legal_pct": y_below,
            "above_legal_pct": y_above,
        },
        "cb": {
            "min": int(Cb.min()),
            "max": int(Cb.max()),
            "mean": round(cb_mean, 2),
            "offset_from_512": round(cb_mean - 512.0, 2),
            "below_legal_pct": round(float(np.mean(Cb < 64) * 100.0), 3),
            "above_legal_pct": round(float(np.mean(Cb > 960) * 100.0), 3),
        },
        "cr": {
            "min": int(Cr.min()),
            "max": int(Cr.max()),
            "mean": round(cr_mean, 2),
            "offset_from_512": round(cr_mean - 512.0, 2),
            "below_legal_pct": round(float(np.mean(Cr < 64) * 100.0), 3),
            "above_legal_pct": round(float(np.mean(Cr > 960) * 100.0), 3),
        },
        "hist_y": hist_y,
        "hist_cb": hist_cb,
        "hist_cr": hist_cr,
    }
