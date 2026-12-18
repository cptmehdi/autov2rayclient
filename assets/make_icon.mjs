// Generates assets/icon.png (512 px) and assets/icon.ico from one minimal
// vector mark: a deep-navy rounded square with a two-tone "V".
// Run: bun assets/make_icon.mjs [preview.png]
import { deflateSync } from "node:zlib";
import { writeFileSync } from "node:fs";

const TOP = [32, 44, 68];
const BOTTOM = [10, 16, 30];
const WHITE = [248, 250, 252];
const BLUE = [56, 189, 248];

function sdRoundBox(px, py, cx, cy, hw, hh, r) {
  const qx = Math.abs(px - cx) - (hw - r);
  const qy = Math.abs(py - cy) - (hh - r);
  const ax = Math.max(qx, 0);
  const ay = Math.max(qy, 0);
  return Math.hypot(ax, ay) + Math.min(Math.max(qx, qy), 0) - r;
}

function sdSegment(px, py, ax, ay, bx, by) {
  const dx = bx - ax;
  const dy = by - ay;
  const t = Math.max(0, Math.min(1, ((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy)));
  return Math.hypot(px - (ax + dx * t), py - (ay + dy * t));
}

function mix(a, b, t) {
  return [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
}

function sample(px, py) {
  const dBox = sdRoundBox(px, py, 0.5, 0.5, 0.47, 0.47, 0.22);
  if (dBox > 0) return null;
  let color = mix(TOP, BOTTOM, Math.min(1, Math.max(0, (py - 0.03) / 0.94)));
  if (dBox > -0.014) color = mix(color, [255, 255, 255], 0.09);
  const dLeft = sdSegment(px, py, 0.215, 0.255, 0.5, 0.745) - 0.063;
  const dRight = sdSegment(px, py, 0.5, 0.745, 0.785, 0.255) - 0.063;
  const dV = Math.min(dLeft, dRight);
  if (dV <= 0) color = dRight <= dLeft ? BLUE : WHITE;
  return color;
}

function render(size) {
  const ss = size <= 64 ? 8 : 4;
  const out = new Uint8Array(size * size * 4);
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      let r = 0, g = 0, b = 0, a = 0;
      for (let sy = 0; sy < ss; sy++) {
        for (let sx = 0; sx < ss; sx++) {
          const px = (x + (sx + 0.5) / ss) / size;
          const py = (y + (sy + 0.5) / ss) / size;
          const c = sample(px, py);
          if (c) {
            r += c[0];
            g += c[1];
            b += c[2];
            a += 1;
          }
        }
      }
      const n = ss * ss;
      const o = (y * size + x) * 4;
      if (a > 0) {
        out[o] = Math.round(r / a);
        out[o + 1] = Math.round(g / a);
        out[o + 2] = Math.round(b / a);
        out[o + 3] = Math.round((a / n) * 255);
      }
    }
  }
  return out;
}

const CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    table[n] = c >>> 0;
  }
  return table;
})();

function crc32(bytes) {
  let c = 0xffffffff;
  for (const byte of bytes) c = CRC_TABLE[(c ^ byte) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function chunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length);
  const body = Buffer.concat([Buffer.from(type, "ascii"), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(body));
  return Buffer.concat([len, body, crc]);
}

function encodePng(rgba, width, height) {
  const raw = Buffer.alloc((width * 4 + 1) * height);
  for (let y = 0; y < height; y++) {
    raw[y * (width * 4 + 1)] = 0;
    Buffer.from(rgba.buffer, rgba.byteOffset + y * width * 4, width * 4).copy(raw, y * (width * 4 + 1) + 1);
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8;
  ihdr[9] = 6;
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    chunk("IHDR", ihdr),
    chunk("IDAT", deflateSync(raw, { level: 9 })),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

function encodeIco(sizes) {
  const blobs = sizes.map((size) => encodePng(render(size), size, size));
  const header = Buffer.alloc(6 + 16 * sizes.length);
  header.writeUInt16LE(0, 0);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(sizes.length, 4);
  let offset = header.length;
  sizes.forEach((size, i) => {
    const e = 6 + i * 16;
    header[e] = size >= 256 ? 0 : size;
    header[e + 1] = size >= 256 ? 0 : size;
    header[e + 2] = 0;
    header[e + 3] = 0;
    header.writeUInt16LE(1, e + 4);
    header.writeUInt16LE(32, e + 6);
    header.writeUInt32LE(blobs[i].length, e + 8);
    header.writeUInt32LE(offset, e + 12);
    offset += blobs[i].length;
  });
  return Buffer.concat([header, ...blobs]);
}

function preview() {
  const w = 760, h = 340;
  const sheet = new Uint8Array(w * h * 4);
  const sizes = [16, 24, 32, 48, 64, 96, 128];
  const icons = sizes.map((s) => ({ s, px: render(s) }));
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const dark = x >= w / 2;
      const o = (y * w + x) * 4;
      const base = dark ? 15 : 243;
      sheet[o] = base;
      sheet[o + 1] = base;
      sheet[o + 2] = dark ? 23 : 244;
      sheet[o + 3] = 255;
    }
  }
  for (const half of [0, 1]) {
    let cx = half * (w / 2) + 24;
    const cy = h / 2;
    for (const { s, px } of icons) {
      const x0 = cx;
      const y0 = Math.round(cy - s / 2);
      for (let y = 0; y < s; y++) {
        for (let x = 0; x < s; x++) {
          const src = (y * s + x) * 4;
          const dst = ((y0 + y) * w + x0 + x) * 4;
          const a = px[src + 3] / 255;
          sheet[dst] = Math.round(px[src] * a + sheet[dst] * (1 - a));
          sheet[dst + 1] = Math.round(px[src + 1] * a + sheet[dst + 1] * (1 - a));
          sheet[dst + 2] = Math.round(px[src + 2] * a + sheet[dst + 2] * (1 - a));
          sheet[dst + 3] = 255;
        }
      }
      cx += s + 18;
    }
  }
  return encodePng(sheet, w, h);
}

const big = render(512);
writeFileSync(new URL("./icon.png", import.meta.url), encodePng(big, 512, 512));
writeFileSync(new URL("./icon.ico", import.meta.url), encodeIco([16, 32, 48, 64, 128, 256]));
if (process.argv[2]) writeFileSync(process.argv[2], preview());
console.log("icon.png + icon.ico written");
