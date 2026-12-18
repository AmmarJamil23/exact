// PNG asset pixels and resizing for builds without ImageIO or sips.
import { deflateSync, inflateSync } from 'node:zlib';
import { readFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { encodePng } from '../../scripts/png.mjs';

const signature = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);
const crcTable = Uint32Array.from({ length: 256 }, (_, n) => {
  for (let i = 0; i < 8; i++) n = n & 1 ? 0xedb88320 ^ (n >>> 1) : n >>> 1;
  return n >>> 0;
});
const crc32 = bytes => { let n = 0xffffffff; for (const byte of bytes) n = crcTable[(n ^ byte) & 255] ^ (n >>> 8); return (n ^ 0xffffffff) >>> 0; };
const paeth = (a, b, c) => { const p = a + b - c, da = Math.abs(p - a), db = Math.abs(p - b), dc = Math.abs(p - c); return da <= db && da <= dc ? a : db <= dc ? b : c; };

// ICC matrix/TRC profiles can retain their samples under CoreUI's standard
// spaces. Check colorimetry, never a profile's editable description.
function profileSpace(profile) {
  const fail = () => { throw new Error('host/apple: unsupported or malformed PNG color profile'); };
  if (profile.length < 132 || profile.readUInt32BE() !== profile.length || profile.toString('ascii', 36, 40) !== 'acsp' || profile.toString('ascii', 16, 24) !== 'RGB XYZ ') fail();
  const count = profile.readUInt32BE(128), tags = new Map();
  if (132 + count * 12 > profile.length) fail();
  for (let i = 0; i < count; i++) {
    const at = 132 + i * 12, name = profile.toString('ascii', at, at + 4), start = profile.readUInt32BE(at + 4), length = profile.readUInt32BE(at + 8);
    if (start < 132 + count * 12 || start + length > profile.length || tags.has(name) || /^(A2B|B2A)/.test(name)) fail();
    tags.set(name, profile.subarray(start, start + length));
  }
  const near = (actual, expected) => actual.length === expected.length && actual.every((n, i) => Math.abs(n - expected[i]) < 0.0002);
  const numbers = (name, type, offset, count) => {
    const tag = tags.get(name); if (!tag || tag.length < offset + count * 4 || tag.toString('ascii', 0, 4) !== type) fail();
    return Array.from({ length: count }, (_, i) => tag.readInt32BE(offset + i * 4) / 65536);
  };
  if (!near(numbers('wtpt', 'XYZ ', 8, 3), [0.9642, 1, 0.8249])) fail();
  for (const name of ['rTRC', 'gTRC', 'bTRC']) {
    const tag = tags.get(name); if (!tag || tag.length !== 32 || tag.readUInt16BE(8) !== 3 || !near(numbers(name, 'para', 12, 5), [2.4, 1 / 1.055, 0.055 / 1.055, 1 / 12.92, 0.04045])) fail();
  }
  const matrix = ['rXYZ', 'gXYZ', 'bXYZ'].flatMap(name => numbers(name, 'XYZ ', 8, 3));
  // D50-adapted sRGB and Display P3; ICC uses signed 16.16 components.
  if (near(matrix, [0.43607, 0.22250, 0.01393, 0.38506, 0.71688, 0.09710, 0.14308, 0.06062, 0.71417])) return 1;
  if (near(matrix, [0.51513, 0.24119, -0.00105, 0.29199, 0.69223, 0.04188, 0.15712, 0.06657, 0.78419])) return 3;
  fail();
}

function exifOrientation(bytes) {
  const fail = () => { throw new Error('host/apple: malformed PNG EXIF metadata'); };
  if (bytes.length < 8 || !['II', 'MM'].includes(bytes.toString('ascii', 0, 2))) fail();
  const endian = bytes[0] === 73 ? 'LE' : 'BE', u16 = at => bytes[`readUInt16${endian}`](at), u32 = at => bytes[`readUInt32${endian}`](at);
  if (u16(2) !== 42) fail();
  const start = u32(4); if (start < 8 || start + 2 > bytes.length) fail();
  const count = u16(start); if (start + 2 + count * 12 + 4 > bytes.length) fail();
  for (let i = 0; i < count; i++) {
    const at = start + 2 + i * 12;
    if (u16(at) === 0x112) { if (u16(at + 2) !== 3 || u32(at + 4) !== 1) fail(); return u16(at + 8); }
  }
  return 1;
}

const SRGB_CHRM = [31270, 32900, 64000, 33000, 30000, 60000, 15000, 6000];
const P3_CHRM = [31270, 32900, 68000, 32000, 26500, 69000, 15000, 6000];
const sameChrm = (chrm, expected) => Buffer.isBuffer(chrm) && chrm.length === 32 && expected.every((value, i) => Math.abs(chrm.readUInt32BE(i * 4) - value) <= 20);
const fail16BitTinted = file => {
  throw new Error(`host/apple: 16-bit tinted icon${file ? ` ${file}` : ''} is not supported by the portable compiler yet; export it at 8 bits`);
};

/** Validate the PNG signature and IHDR chunk before inspecting color profiles or decoding scanlines. */
export function pngHeader(bytes) {
  const fail = reason => { throw new Error(`host/apple: invalid PNG: ${reason}`); };
  if (!bytes.subarray(0, 8).equals(signature)) fail('signature');
  if (bytes.length < 20) fail('truncated chunk');
  const length = bytes.readUInt32BE(8), end = 20 + length;
  if (end > bytes.length) fail('truncated chunk data');
  const name = bytes.toString('ascii', 12, 16), value = bytes.subarray(16, end - 4);
  if (crc32(bytes.subarray(12, end - 4)) !== bytes.readUInt32BE(end - 4)) fail(`${name} checksum`);
  if (name !== 'IHDR') fail('IHDR must come first');
  if (length !== 13) fail('IHDR');
  const width = value.readUInt32BE(0), height = value.readUInt32BE(4), depth = value[8], type = value[9], interlace = value[12];
  const depths = { 0: [1, 2, 4, 8, 16], 2: [8, 16], 3: [1, 2, 4, 8], 4: [8, 16], 6: [8, 16] };
  if (!width || !height || width * height > 64 * 1024 * 1024 || !depths[type]?.includes(depth) || value[10] || value[11] || interlace > 1) fail('dimensions or format');
  return { width, height, depth, type, interlace };
}

/** PNG 3 scanlines, including palettes, transparency, 16-bit samples and Adam7. */
export function pngPixels(bytes, { reject16Bit = '' } = {}) {
  const fail = reason => { throw new Error(`host/apple: invalid PNG: ${reason}`); };
  const { width, height, depth, type, interlace } = pngHeader(bytes);
  let palette, transparency, gamma, rawIccp, rawCicp, rawChrm, profile, cicp, space, srgb = false, ended = false;
  const data = [], rawExifs = [];
  for (let offset = 33; offset < bytes.length;) {
    if (offset + 12 > bytes.length) fail('truncated chunk');
    const length = bytes.readUInt32BE(offset), end = offset + 12 + length;
    if (end > bytes.length) fail('truncated chunk data');
    const name = bytes.toString('ascii', offset + 4, offset + 8), value = bytes.subarray(offset + 8, end - 4);
    if (crc32(bytes.subarray(offset + 4, end - 4)) !== bytes.readUInt32BE(end - 4)) fail(`${name} checksum`);
    if (name === 'IHDR') fail('IHDR');
    else if (name === 'PLTE') {
      if (!length || length % 3 || length > 768) fail('palette'); palette = value;
    } else if (name === 'tRNS') transparency = value;
    else if (name === 'gAMA') { if (length !== 4 || !value.readUInt32BE()) fail('gamma'); gamma = value.readUInt32BE(); }
    else if (name === 'sRGB') { if (length !== 1 || value[0] > 3) fail('sRGB'); srgb = true; }
    else if (name === 'cHRM') { if (rawChrm || length !== 32) fail('cHRM'); rawChrm = value; }
    else if (name === 'IDAT') data.push(value);
    else if (name === 'IEND') { if (length || end !== bytes.length) fail('IEND'); ended = true; break; }
    else if (name === 'iCCP') {
      const separator = value.indexOf(0); if (rawIccp || separator < 1 || separator > 79 || value[separator + 1] !== 0) fail('color profile');
      rawIccp = value.subarray(separator + 2);
    } else if (name === 'cICP') {
      if (rawCicp || length !== 4) fail('cICP');
      rawCicp = value;
    } else if (name === 'eXIf') rawExifs.push(value);
    else if (name[0] === name[0].toUpperCase()) fail(`unknown critical chunk ${name}`);
    offset = end;
  }
  if (!ended || !data.length || type === 3 && !palette) fail('missing image data or palette');
  if (transparency && (type === 0 ? transparency.length !== 2 : type === 2 ? transparency.length !== 6 : type === 3 ? transparency.length > palette.length / 3 : true)) fail('transparency');
  if (reject16Bit && depth === 16) fail16BitTinted(reject16Bit);
  if (rawIccp) {
    profile = inflateSync(rawIccp, { maxOutputLength: 512 * 1024 });
    space = profileSpace(profile);
  }
  if (rawCicp) {
    const target = { 1: 1, 12: 3 }[rawCicp[0]];
    if (!target || rawCicp[1] !== 13 || rawCicp[2] !== 0 || rawCicp[3] !== 1 || space != null && space !== target) throw new Error('host/apple: unsupported PNG cICP color space');
    space = target; cicp = rawCicp;
  }
  for (const exif of rawExifs) if (exifOrientation(exif) !== 1) throw new Error('host/apple: portable PNG EXIF rotation is not implemented yet');
  if (!profile && !srgb && gamma != null && ![45455, 100000].includes(gamma)) throw new Error(`host/apple: portable PNG gamma ${gamma} is not implemented yet`);
  const chrm = !profile && !srgb ? rawChrm : undefined;
  const channels = { 0: 1, 2: 3, 3: 1, 4: 2, 6: 4 }[type], bits = channels * depth, bpp = Math.max(1, Math.ceil(bits / 8));
  const passes = interlace ? [[0, 0, 8, 8], [4, 0, 8, 8], [0, 4, 4, 8], [2, 0, 4, 4], [0, 2, 2, 4], [1, 0, 2, 2], [0, 1, 1, 2]] : [[0, 0, 1, 1]];
  const shapes = passes.map(([x, y, dx, dy]) => ({ x, y, dx, dy, w: Math.max(0, Math.ceil((width - x) / dx)), h: Math.max(0, Math.ceil((height - y) / dy)) }));
  const size = shapes.reduce((sum, p) => sum + (p.w && p.h ? (1 + Math.ceil(p.w * bits / 8)) * p.h : 0), 0);
  const raw = inflateSync(Buffer.concat(data), { maxOutputLength: size });
  if (raw.length !== size) fail('scanline length');
  const output = Buffer.alloc(width * height * 4), maximum = 2 ** depth - 1;
  let offset = 0;
  for (const p of shapes) {
    if (!p.w || !p.h) continue;
    const stride = Math.ceil(p.w * bits / 8); let previous = Buffer.alloc(stride);
    for (let y = 0; y < p.h; y++) {
      const filter = raw[offset++], row = Buffer.from(raw.subarray(offset, offset + stride)); offset += stride;
      if (filter > 4) fail('scanline filter');
      for (let i = 0; i < stride; i++) {
        const a = i >= bpp ? row[i - bpp] : 0, b = previous[i], c = i >= bpp ? previous[i - bpp] : 0;
        row[i] = (row[i] + [0, a, b, Math.floor((a + b) / 2), paeth(a, b, c)][filter]) & 255;
      }
      for (let x = 0; x < p.w; x++) {
        const sample = i => depth === 16 ? row.readUInt16BE((x * channels + i) * 2) : depth === 8 ? row[x * channels + i] : row[Math.floor(x * depth / 8)] >> (8 - depth - x * depth % 8) & maximum;
        const values = Array.from({ length: channels }, (_, i) => sample(i));
        const byte = n => Math.round(n * 255 / maximum);
        let rgba;
        if (type === 3) {
          const index = values[0]; if (index * 3 >= palette.length) fail('palette index');
          rgba = [...palette.subarray(index * 3, index * 3 + 3), transparency?.[index] ?? 255];
        } else if (type === 0 || type === 4) {
          rgba = [byte(values[0]), byte(values[0]), byte(values[0]), type === 4 ? byte(values[1]) : transparency && values[0] === transparency.readUInt16BE(0) ? 0 : 255];
        } else {
          rgba = [...values.slice(0, 3).map(byte), type === 6 ? byte(values[3]) : transparency && values.slice(0, 3).every((n, i) => n === transparency.readUInt16BE(i * 2)) ? 0 : 255];
        }
        output.set(rgba, ((p.y + y * p.dy) * width + p.x + x * p.dx) * 4);
      }
      previous = row;
    }
  }
  return { width, height, data: output, depth, profile, cicp, ...(chrm ? { chrm, ...(gamma != null ? { gamma } : {}) } : {}), space: space ?? (!srgb && gamma === 100000 ? 5 : 1) };
}

/** `icon`: report `opaque` (as tinted art always does), so an app icon rendition carries actool's opacity flag:
 * App Store validation rejects a large app icon without it as "transparent or contains an alpha channel" (90717). */
export function bitmapPixels(image, { monochrome = false, icon = false, file = '' } = {}) {
  if (monochrome && image.depth === 16) fail16BitTinted(file);
  if (monochrome && (image.space ?? 1) !== 1)
    throw new Error(`host/apple: unsupported tinted icon color space ${{ 2: 'gray gamma 22', 3: 'display-p3', 5: 'extended linear srgb' }[image.space] ?? image.space}${file ? ` in ${file}` : ''}`);
  if (monochrome && image.chrm && !sameChrm(image.chrm, SRGB_CHRM))
    throw new Error(`host/apple: unsupported tinted icon color space ${sameChrm(image.chrm, P3_CHRM) ? 'display-p3' : 'cHRM'} primaries${file ? ` in ${file}` : ''}`);
  let gray = monochrome, opaque = true;
  // Classify grayscale after premultiplying alpha, matching actool's 8-bit rounding.
  if (gray) for (let i = 0; i < image.data.length; i += 4) {
    const alpha = image.data[i + 3];
    if (!alpha || (image.data[i] === image.data[i + 1] && image.data[i] === image.data[i + 2])) continue;
    const red = Math.round(image.data[i] * alpha / 255);
    if (red !== Math.round(image.data[i + 1] * alpha / 255) || red !== Math.round(image.data[i + 2] * alpha / 255)) { gray = false; break; }
  }
  const bpp = gray ? 2 : 4, stride = Math.ceil(image.width * bpp / 16) * 16, pixels = Buffer.alloc(stride * image.height);
  for (let y = 0; y < image.height; y++) for (let x = 0; x < image.width; x++) {
    const source = (y * image.width + x) * 4, dest = y * stride + x * bpp, alpha = image.data[source + 3];
    if (alpha !== 255) opaque = false;
    if (gray) pixels[dest] = Math.round(image.data[source] * alpha / 255);
    else for (let c = 0; c < 3; c++) pixels[dest + c] = Math.round(image.data[source + 2 - c] * alpha / 255);
    pixels[dest + bpp - 1] = alpha;
  }
  return { width: image.width, height: image.height, stride, pixels, space: gray ? 2 : image.space ?? 1, ...(gray ? { format: 0x47413820 } : {}), ...(monochrome || icon ? { opaque } : {}) };
}

const sinc = value => value === 0 ? 1 : Math.sin(Math.PI * value) / (Math.PI * value);
function contributions(from, to) {
  const ratio = from / to, support = Math.max(1, ratio);
  return Array.from({ length: to }, (_, i) => {
    const center = (i + 0.5) * ratio - 0.5, weights = new Map();
    for (let j = Math.ceil(center - support * 3); j <= Math.floor(center + support * 3); j++) {
      const distance = (center - j) / support, weight = sinc(distance) * sinc(distance / 3), index = Math.max(0, Math.min(from - 1, j));
      weights.set(index, (weights.get(index) ?? 0) + weight);
    }
    const sum = [...weights.values()].reduce((a, b) => a + b, 0);
    return [...weights].map(([index, weight]) => [index, weight / sum]);
  });
}

/** Lanczos3 in premultiplied space keeps transparent borders free of color fringes. */
export function resizePixels(image, width, height) {
  if (![width, height].every(n => Number.isInteger(n) && n > 0) || width * height > 64 * 1024 * 1024) throw new Error('host/apple: invalid resized image dimensions');
  if (width === image.width && height === image.height) return image;
  const xs = contributions(image.width, width), ys = contributions(image.height, height);
  const horizontal = new Float32Array(width * image.height * 4), data = Buffer.alloc(width * height * 4);
  for (let y = 0; y < image.height; y++) for (let x = 0; x < width; x++) for (const [sx, weight] of xs[x]) {
    const from = (y * image.width + sx) * 4, to = (y * width + x) * 4, alpha = image.data[from + 3];
    for (let c = 0; c < 4; c++) horizontal[to + c] += image.data[from + c] * (c === 3 ? 1 : alpha / 255) * weight;
  }
  for (let y = 0; y < height; y++) for (let x = 0; x < width; x++) {
    const channels = [0, 0, 0, 0], to = (y * width + x) * 4;
    for (const [sy, weight] of ys[y]) for (let c = 0; c < 4; c++) channels[c] += horizontal[(sy * width + x) * 4 + c] * weight;
    data[to + 3] = Math.max(0, Math.min(255, Math.round(channels[3])));
    for (let c = 0; c < 3; c++) data[to + c] = data[to + 3] ? Math.max(0, Math.min(255, Math.round(channels[c] * 255 / channels[3]))) : 0;
  }
  return { width, height, data, profile: image.profile, cicp: image.cicp, ...(image.chrm ? { chrm: image.chrm, ...(image.gamma != null ? { gamma: image.gamma } : {}) } : {}), space: image.space ?? 1 };
}

/** Several square sizes of one PNG, decoded once: `sizes` is [[px, outPath], ...]. */
export function resizeSquares(source, sizes) {
  const image = pngPixels(readFileSync(source));
  for (const [px, output] of sizes) writeFileSync(output, pngBytes(resizePixels(image, px, px)));
}

export function resizeImageCommand(args) {
  let width, height, source, output;
  if (args.length === 6 && args[0] === '-z' && args[4] === '--out') {
    height = Number(args[1]); width = Number(args[2]); source = args[3]; output = args[5];
  } else if (args.length === 5 && args[0] === '--resampleWidth' && args[3] === '--out') {
    width = Number(args[1]); source = args[2]; output = args[4];
  } else throw new Error('host/apple: unsupported portable image resize arguments');
  const image = pngPixels(readFileSync(source));
  height ??= Math.max(1, Math.round(image.height * width / image.width));
  const result = resizePixels(image, width, height);
  writeFileSync(output, pngBytes(result));
}

/** The SVG form of sips used by the catalog builder on a non-Apple host.
 * The browser draws each scale from the vector source, including its CSS. */
export async function rasterSvgCommand(args) {
  if (args.length !== 8 || args.slice(0, 4).join(' ') !== '-s format png -Z' || args[6] !== '--out')
    throw new Error('host/apple: unsupported SVG raster arguments');
  const side = Number(args[4]);
  if (!Number.isInteger(side) || side < 1 || side > 4096) throw new Error('host/apple: invalid SVG raster size');
  const { chromium: pick } = await import('../../scripts/agent-launch.mjs');
  const { chromium } = await import('playwright-core');
  const selected = pick();
  if (selected.unavailable) throw new Error(selected.unavailable);
  const browser = await chromium.launch({ executablePath: selected.executable, headless: true, args: ['--no-sandbox'] });
  try {
    const page = await browser.newPage();
    await page.route('**/*', route => route.abort());
    const png = await page.evaluate(async ({ source, side }) => {
      const image = new Image();
      image.src = 'data:image/svg+xml;base64,' + source;
      await image.decode();
      const fit = side / Math.max(image.naturalWidth, image.naturalHeight);
      const canvas = document.createElement('canvas');
      canvas.width = Math.max(1, Math.round(image.naturalWidth * fit));
      canvas.height = Math.max(1, Math.round(image.naturalHeight * fit));
      canvas.getContext('2d').drawImage(image, 0, 0, canvas.width, canvas.height);
      return canvas.toDataURL('image/png').split(',')[1];
    }, { source: readFileSync(args[5]).toString('base64'), side });
    writeFileSync(args[7], Buffer.from(png, 'base64'));
  } finally { await browser.close(); }
}

export function pngBytes(image, { rgb = false } = {}) {
  const png = encodePng(rgb ? { ...image, rgb } : image);
  const wrap = (name, data) => {
    const chunk = Buffer.alloc(data.length + 12);
    chunk.writeUInt32BE(data.length); chunk.write(name, 4); data.copy(chunk, 8);
    chunk.writeUInt32BE(crc32(chunk.subarray(4, -4)), chunk.length - 4);
    return chunk;
  };
  if (image.profile) return Buffer.concat([png.subarray(0, 33), wrap('iCCP', Buffer.concat([Buffer.from('Exact source profile\0\0'), deflateSync(image.profile)])), png.subarray(33)]);
  const extra = [];
  if (image.cicp) extra.push(wrap('cICP', image.cicp));
  const gamma = !image.cicp && image.space === 5 ? 100000 : image.chrm && image.gamma != null ? image.gamma : null;
  if (gamma != null) { const value = Buffer.alloc(4); value.writeUInt32BE(gamma); extra.push(wrap('gAMA', value)); }
  if (image.chrm) extra.push(wrap('cHRM', image.chrm));
  return extra.length ? Buffer.concat([png.subarray(0, 33), ...extra, png.subarray(33)]) : png;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    const args = process.argv.slice(2);
    if (args[0] === '-s') rasterSvgCommand(args).catch(error => { console.error(error.message); process.exitCode = 1; });
    else resizeImageCommand(args);
  }
  catch (error) { console.error(error.message); process.exitCode = 1; }
}
