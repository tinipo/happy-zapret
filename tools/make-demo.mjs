// node make-demo.mjs frames demo.gif
// Lexical order. 000-04.png = 40 ms, 001-120.png = 1.2 s.
// Input: flat, equal-sized 8-bit RGB or RGBA captures from the UI harness.
import { readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { inflateSync } from 'node:zlib';

const check = (condition, message) => { if (!condition) throw new Error(message); };
const word = n => [n & 255, n >>> 8];
const rgb = n => [n >>> 16, (n >>> 8) & 255, n & 255];

function readPng(file) {
    const data = readFileSync(file);
    check(data.subarray(0, 8).toString('hex') === '89504e470d0a1a0a', 'Invalid PNG: ' + file);
    const w = data.readUInt32BE(16), h = data.readUInt32BE(20);
    check(w && h && w <= 65535 && h <= 65535 && w * h <= 16777216, 'Unsupported PNG dimensions: ' + file);
    const bpp = data[25] === 2 ? 3 : data[25] === 6 ? 4 : 0;
    check(bpp && data[24] === 8 && data[28] === 0, 'Expected non-interlaced RGB8 or RGBA8: ' + file);
    const chunks = [];
    for (let p = 8; p + 12 <= data.length;) {
        const n = data.readUInt32BE(p), type = data.toString('ascii', p + 4, p + 8);
        check(p + n + 12 <= data.length, 'Truncated PNG chunk: ' + file);
        if (type === 'IDAT') chunks.push(data.subarray(p + 8, p + 8 + n));
        if (type === 'IEND') break;
        p += n + 12;
    }
    const stride = 1 + w * bpp;
    const scan = inflateSync(Buffer.concat(chunks), { maxOutputLength: h * stride });
    check(scan.length === h * stride, 'Incomplete PNG: ' + file);
    const pixels = new Uint32Array(w * h);
    for (let y = 0, k = 0; y < h; ++y) {
        const row = y * stride, filter = scan[row];
        check(filter <= 4, 'Invalid PNG filter: ' + file);
        for (let i = row + 1; filter && i < row + stride; ++i) {
            const left = i > row + bpp ? scan[i - bpp] : 0;
            const up = y ? scan[i - stride] : 0;
            const corner = y && i > row + bpp ? scan[i - stride - bpp] : 0;
            if (filter === 1) scan[i] += left;
            else if (filter === 2) scan[i] += up;
            else if (filter === 3) scan[i] += (left + up) >>> 1;
            else {
                const a = Math.abs(up - corner), b = Math.abs(left - corner);
                const c = Math.abs(left + up - 2 * corner);
                scan[i] += a <= b && a <= c ? left : b <= c ? up : corner;
            }
        }
        for (let p = row + 1; p < row + stride; p += bpp) {
            const alpha = bpp === 4 ? scan[p + 3] / 255 : 1;
            pixels[k++] = (Math.round(scan[p] * alpha) << 16)
                | (Math.round(scan[p + 1] * alpha) << 8) | Math.round(scan[p + 2] * alpha);
        }
    }
    return { w, h, pixels };
}

// Use one weighted median-cut palette for the entire animation to prevent
// color flicker. Index 255 stays transparent for unchanged pixels.
function palette(hist) {
    function box(colors) {
        const sum = [0, 0, 0], square = [0, 0, 0];
        let weight = 0;
        for (const color of colors) {
            const count = color[3];
            weight += count;
            for (let i = 0; i < 3; i++) {
                sum[i] += color[i] * count;
                square[i] += color[i] ** 2 * count;
            }
        }
        const mean = sum.map(n => Math.round(n / weight));
        const variance = square.map((v, i) => v - sum[i] ** 2 / weight);
        const score = colors.length > 1 ? Math.max(...variance) : 0;
        return { colors, mean, weight, score, axis: variance.indexOf(score) };
    }
    const boxes = [box(Array.from(hist, ([color, count]) => [...rgb(color), count]))];
    while (boxes.length < 255) {
        const group = boxes.reduce((best, item) => item.score > best.score ? item : best);
        if (!group.score) break;
        const { colors, weight, axis } = group;
        colors.sort((a, b) => a[axis] - b[axis]);
        let i = 0, acc = 0;
        do { acc += colors[i++][3]; } while (acc < weight / 2 && i < colors.length - 1);
        boxes.splice(boxes.indexOf(group), 1, box(colors.slice(0, i)), box(colors.slice(i)));
    }
    const table = Buffer.alloc(256 * 3);
    boxes.forEach(({ mean }, i) => table.set(mean, i * 3));
    for (const key of hist.keys()) {
        const [r, g, b] = rgb(key);
        let best = Infinity, index = 0;
        for (let i = 0; i < boxes.length; ++i) {
            const m = boxes[i].mean;
            const d = (r - m[0]) ** 2 + (g - m[1]) ** 2 + (b - m[2]) ** 2;
            if (d < best) { best = d; index = i; }
        }
        hist.set(key, index);
    }
    return table;
}

// GIF LZW, little-endian bit packing. The decoder adds dictionary entries
// one code later than the encoder, including at the final width boundary.
function lzw(pixels) {
    const dict = new Map(), out = [];
    let bits = 9, next = 258, pending = 0, shift = 0;
    function emit(code) {
        pending |= code << shift;
        shift += bits;
        while (shift >= 8) {
            out.push(pending & 255);
            pending >>>= 8;
            shift -= 8;
        }
        if (next === 1 << bits && bits < 12) ++bits;
    }
    emit(256);
    let phrase = pixels[0];
    for (let i = 1; i < pixels.length; ++i) {
        const c = pixels[i], key = phrase << 8 | c, found = dict.get(key);
        if (found !== undefined) { phrase = found; continue; }
        emit(phrase);
        if (next < 4096) dict.set(key, next++);
        else { emit(256); dict.clear(); next = 258; bits = 9; }
        phrase = c;
    }
    emit(phrase);
    emit(257);
    if (shift) out.push(pending & 255);
    const bytes = Buffer.from(out), parts = [Buffer.from([8])];
    for (let i = 0; i < bytes.length; i += 255) {
        const part = bytes.subarray(i, i + 255);
        parts.push(Buffer.from([part.length]), part);
    }
    parts.push(Buffer.from([0]));
    return Buffer.concat(parts);
}

function frame(w, h, current, previous, delay) {
    let l = w, r = -1, t = h, b = -1;
    if (!previous) { l = 0; t = 0; r = w - 1; b = h - 1; }
    else for (let i = 0; i < current.length; ++i) {
        if (current[i] === previous[i]) continue;
        const x = i % w, y = Math.floor(i / w);
        l = Math.min(l, x); t = Math.min(t, y);
        r = Math.max(r, x); b = Math.max(b, y);
    }
    if (r < l) l = r = t = b = 0; // one transparent pixel preserves a pause
    const width = r - l + 1, height = b - t + 1;
    const pixels = Buffer.alloc(width * height);
    for (let y = t, k = 0; y <= b; ++y) {
        for (let i = y * w + l; i <= y * w + r; ++i) {
            pixels[k++] = previous && current[i] === previous[i] ? 255 : current[i];
        }
    }
    return Buffer.concat([Buffer.from([
        0x21, 0xf9, 4, previous ? 5 : 4, ...word(delay), 255, 0,
        0x2c, ...word(l), ...word(t), ...word(width), ...word(height), 0
    ]), lzw(pixels)]);
}

function main(dir, output) {
    check(dir && /\.gif$/i.test(output), 'Usage: node make-demo.mjs <frame-directory> <output.gif>');
    const files = readdirSync(dir).filter(name => /\.png$/i.test(name)).sort().map(name => {
        const delay = Number(name.match(/[-_](\d+)\.png$/i)?.[1] ?? 4);
        check(delay >= 1 && delay <= 65535, 'Invalid delay in ' + name);
        return { path: join(dir, name), delay };
    });
    check(files.length, 'No PNG files in ' + dir);
    const hist = new Map();
    let width, height, duration = 0;
    for (const { path, delay } of files) {
        const { w, h, pixels } = readPng(path);
        width ??= w; height ??= h;
        check(width === w && height === h, 'All frames must be the same size: ' + path);
        for (const pixel of pixels) hist.set(pixel, (hist.get(pixel) ?? 0) + 1);
        duration += delay;
    }
    const blocks = [
        Buffer.from('GIF89a'), Buffer.from([...word(width), ...word(height), 0xf7, 0, 0]),
        palette(hist), Buffer.from([0x21, 0xff, 11]), Buffer.from('NETSCAPE2.0'),
        Buffer.from([3, 1, 0, 0, 0])
    ];
    let previous;
    for (const { path, delay } of files) {
        const { pixels } = readPng(path);
        const current = Buffer.alloc(pixels.length);
        for (let i = 0; i < pixels.length; ++i) current[i] = hist.get(pixels[i]);
        blocks.push(frame(width, height, current, previous, delay));
        previous = current;
    }
    blocks.push(Buffer.from([0x3b]));
    const result = Buffer.concat(blocks);
    writeFileSync(output, result);
    console.log(files.length, 'frames,', width + 'x' + height, duration / 100 + 's,',
        (result.length / 1024).toFixed(1), 'KiB:', resolve(output));
}

try { main(...process.argv.slice(2)); }
catch (error) { console.error(error.message); process.exitCode = 1; }
