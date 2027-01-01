#!/usr/bin/env node
// Node smoke test for the claricle-wasm npm package.
//
// Loads the built package (claricle-wasm/pkg by default, or the path given as
// the first argument / in CLARICLE_WASM_PKG) and exercises the hub on wasm32:
// the format catalog and the full supports matrix, the raster lane
// (SVG <-> PNG, PNG <-> DIB, and the JPEG/WebP/TIFF/GIF/BMP/AVIF/JPEG XL/HEIC/
// PNM/TGA/QOI/DDS codecs), the vector lane (EMF, PDF, PS/EPS, WMF playback
// and WMF writer, CGM), multi-page PDF page selection through convertPage,
// the additive ConvertOptions through convertWithOptions/convertPageWithOptions
// (resize, colour management, tracing preset/mode, background), the
// raster -> vector tracing lane, the QR lane, the conformance lenses
// (PDF/CGM/PostScript/SVG/PNG/EMF), the loss-report shape and the structured
// error mapping. Every supported pair in the 22x22 matrix is converted (either
// bytes + loss or a loud projection refusal).
//
// Prints one PASS/FAIL line per check and exits non-zero when any check
// fails. Build the package first:
//
//   claricle-wasm/scripts/build-npm.sh
//
// Then run:
//
//   node claricle-wasm/js/smoke.mjs [path-to-pkg]

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const packageArg = process.argv[2] || process.env.CLARICLE_WASM_PKG || path.resolve(here, "../pkg");

function resolveEntry(candidate) {
  let resolved = path.resolve(candidate);
  const stat = fs.statSync(resolved);
  if (stat.isDirectory()) {
    const manifest = JSON.parse(fs.readFileSync(path.join(resolved, "package.json"), "utf8"));
    resolved = path.join(resolved, manifest.main || "claricle_wasm.js");
  }
  return resolved;
}

let entry;
let api;
try {
  entry = resolveEntry(packageArg);
  const loaded = await import(pathToFileURL(entry).href);
  api = loaded && typeof loaded.convert === "function" ? loaded : loaded.default;
  if (
    !api ||
    typeof api.convert !== "function" ||
    typeof api.convertPage !== "function" ||
    typeof api.convertWithOptions !== "function" ||
    typeof api.convertPageWithOptions !== "function"
  ) {
    throw new Error(
      `${entry} does not export convert/convertPage/convertWithOptions/convertPageWithOptions/supports/formats/conform/repair`,
    );
  }
} catch (error) {
  console.log(`FAIL load package ${packageArg}: ${error && error.message ? error.message : error}`);
  process.exit(1);
}

const {
  convert,
  convertPage,
  convertWithOptions,
  convertPageWithOptions,
  supports,
  formats,
  conform,
  repair,
} = api;

let passed = 0;
let failed = 0;

function record(ok, name, detail) {
  if (ok) {
    passed += 1;
    console.log(`PASS ${name}${detail ? ` (${detail})` : ""}`);
  } else {
    failed += 1;
    console.log(`FAIL ${name}${detail ? `: ${detail}` : ""}`);
  }
}

function check(name, fn) {
  try {
    record(true, name, fn());
  } catch (error) {
    const message =
      error && error.stack ? String(error.stack).split("\n").slice(0, 2).join(" | ") : String(error);
    record(false, name, message);
  }
}

function must(condition, message) {
  if (!condition) throw new Error(message);
}

const utf8 = (text) => new TextEncoder().encode(text);
const latin1 = (bytes, start, length) =>
  Buffer.from(bytes.subarray(start, start + length)).toString("latin1");

function concatBytes(parts) {
  const total = parts.reduce((sum, part) => sum + part.length, 0);
  const out = new Uint8Array(total);
  let offset = 0;
  for (const part of parts) {
    out.set(part, offset);
    offset += part.length;
  }
  return out;
}

function startsWithBytes(bytes, expected) {
  return bytes.length >= expected.length && expected.every((value, index) => bytes[index] === value);
}

function bytesEqual(left, right) {
  return left.length === right.length && left.every((value, index) => value === right[index]);
}

const PNG_SIGNATURE = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];

function pngSize(bytes) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  return { width: view.getUint32(16), height: view.getUint32(20) };
}

function assertLossShape(loss, context) {
  must(loss !== null && typeof loss === "object", `${context}: loss is not an object`);
  must(typeof loss.faithful === "boolean", `${context}: loss.faithful is not a boolean`);
  must(Array.isArray(loss.entries), `${context}: loss.entries is not an array`);
  for (const entry of loss.entries) {
    must(entry !== null && typeof entry === "object", `${context}: loss entry is not an object`);
    must(
      typeof entry.code === "string" && entry.code.length > 0,
      `${context}: loss entry code is missing`,
    );
    must(typeof entry.detail === "string", `${context}: loss entry detail is not a string`);
  }
  must(
    loss.faithful === (loss.entries.length === 0),
    `${context}: faithful=${loss.faithful} disagrees with ${loss.entries.length} entries`,
  );
}

function lossCodes(loss) {
  return [...new Set(loss.entries.map((entry) => entry.code))].join(",");
}

function expectError(fn, expected, context) {
  let thrown;
  try {
    fn();
  } catch (error) {
    thrown = error;
  }
  must(thrown !== undefined, `${context}: expected a thrown Error, none was thrown`);
  must(thrown instanceof Error, `${context}: thrown value is not an Error`);
  for (const [key, value] of Object.entries(expected)) {
    must(
      thrown[key] === value,
      `${context}: err.${key} is ${JSON.stringify(thrown[key])}, expected ${JSON.stringify(value)}`,
    );
  }
  return thrown;
}

// ---------------------------------------------------------------------------
// Fixtures (the same ones the native hub tests use).
// ---------------------------------------------------------------------------

const SIMPLE_SVG =
  '<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">' +
  '<rect x="1" y="1" width="4" height="4" fill="#ff0000"/></svg>';

const TEXT_SVG =
  '<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20">' +
  '<rect x="0" y="0" width="5" height="5" fill="#000000"/>' +
  '<text x="2" y="12" font-size="10">Hi</text></svg>';

const SIMPLE_PS =
  "%!PS-Adobe-3.0\n" +
  "%%BoundingBox: 0 0 100 100\n" +
  "0.8 0 0 setrgbcolor\n" +
  "newpath 10 20 moveto 40 20 lineto 40 50 lineto 10 50 lineto closepath fill\n" +
  "showpage\n";

const SIMPLE_EPS =
  "%!PS-Adobe-3.0 EPSF-3.0\n" +
  "%%BoundingBox: 0 0 100 100\n" +
  "0 0 1 setrgbcolor\n" +
  "newpath 10 10 moveto 50 10 lineto 50 50 lineto 10 50 lineto closepath fill\n" +
  "showpage\n";

// A two-page PDF (classic xref table, ASCII only so string offsets are byte
// offsets): page 0 draws a red rectangle at the lower left of a 100x100
// page, page 1 a blue rectangle at the upper right.
function twoPagePdf() {
  const page0 = "1 0 0 rg\n10 10 m 40 10 l 40 40 l 10 40 l h f\n";
  const page1 = "0 0 1 rg\n60 60 m 90 60 l 90 90 l 60 90 l h f\n";
  const bodies = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> /Contents 5 0 R >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> /Contents 6 0 R >>",
    `<< /Length ${page0.length} >>\nstream\n${page0}\nendstream`,
    `<< /Length ${page1.length} >>\nstream\n${page1}\nendstream`,
  ];
  let text = "%PDF-1.4\n";
  const offsets = [];
  bodies.forEach((body, index) => {
    offsets.push(text.length);
    text += `${index + 1} 0 obj\n${body}\nendobj\n`;
  });
  const xrefOffset = text.length;
  text += "xref\n0 7\n";
  text += "0000000000 65535 f \n";
  for (const offset of offsets) {
    text += `${String(offset).padStart(10, "0")} 00000 n \n`;
  }
  text += `trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n${xrefOffset}\n%%EOF\n`;
  return utf8(text);
}

// A minimal binary CGM (ISO/IEC 8632-3 short-form elements) drawing one
// green-filled polygon: the same fixture as claricle's `cgm_fill_fixture`.
function cgmString(value) {
  const bytes = utf8(value);
  return concatBytes([new Uint8Array([bytes.length]), bytes]);
}

function cgmI16(values) {
  const out = new Uint8Array(values.length * 2);
  values.forEach((value, index) => {
    out[index * 2] = (value >> 8) & 0xff;
    out[index * 2 + 1] = value & 0xff;
  });
  return out;
}

function cgmShort(classId, elementId, params) {
  must(params.length < 31, "CGM short-form element params exceed 30 bytes");
  const header = ((classId & 0xf) << 12) | ((elementId & 0x7f) << 5) | params.length;
  const out = new Uint8Array(2 + params.length + (params.length % 2));
  out[0] = (header >> 8) & 0xff;
  out[1] = header & 0xff;
  out.set(params, 2);
  return out;
}

const CGM_FILL_FIXTURE = concatBytes([
  cgmShort(0, 1, cgmString("fixture")), // BEGIN METAFILE
  cgmShort(1, 1, cgmI16([1])), // METAFILE VERSION 1
  cgmShort(0, 3, cgmString("P")), // BEGIN PICTURE
  cgmShort(2, 2, cgmI16([1])), // COLOUR SELECTION MODE direct
  cgmShort(2, 6, cgmI16([0, 0, 200, 100])), // VDC EXTENT
  cgmShort(2, 3, cgmI16([0])), // LINE WIDTH SPEC MODE absolute
  cgmShort(2, 5, cgmI16([0])), // EDGE WIDTH SPEC MODE absolute
  cgmShort(0, 4, new Uint8Array(0)), // BEGIN PICTURE BODY
  cgmShort(5, 22, cgmI16([1])), // INTERIOR STYLE solid
  cgmShort(5, 23, new Uint8Array([0, 255, 0])), // FILL COLOUR green
  cgmShort(4, 7, cgmI16([20, 10, 60, 10, 60, 50, 20, 50])), // POLYGON
  cgmShort(0, 5, new Uint8Array(0)), // END PICTURE
  cgmShort(0, 2, new Uint8Array(0)), // END METAFILE
]);

// A standard WMF drawing one red-filled 60x40 rectangle: the same fixture as
// claricle's `wmf_rect_fixture`.
function wmfRecord(functionCode, body) {
  must(body.length % 2 === 0, "WMF record bodies are 16-bit aligned");
  const sizeWords = (6 + body.length) / 2;
  const out = new Uint8Array(6 + body.length);
  const view = new DataView(out.buffer);
  view.setUint32(0, sizeWords, true);
  view.setUint16(4, functionCode, true);
  out.set(body, 6);
  return out;
}

function wmfRectFixture() {
  const records = [
    // CreateBrushIndirect: BS_SOLID red (COLORREF 0x000000FF), hatch 0.
    wmfRecord(0x02fc, [0, 0, 0xff, 0, 0, 0, 0, 0]),
    wmfRecord(0x012d, [0, 0]), // SelectObject: object 0
    wmfRecord(0x012d, [0x08, 0x80]), // SelectObject: NULL_PEN
    // Rectangle: bottom 40, right 60, top 0, left 0.
    wmfRecord(0x041b, [40, 0, 60, 0, 0, 0, 0, 0]),
    wmfRecord(0x0000, []), // EOF
  ];
  const body = concatBytes(records);
  const totalBytes = 18 + body.length;
  const header = new Uint8Array(18);
  const view = new DataView(header.buffer);
  view.setUint16(0, 1, true); // memory metafile
  view.setUint16(2, 9, true); // header size in words
  view.setUint16(4, 0x0300, true); // version
  view.setUint32(6, totalBytes / 2, true);
  view.setUint16(10, 1, true); // object table entries
  view.setUint32(12, 7, true); // largest record in words
  view.setUint16(16, 0, true); // parameters
  return concatBytes([header, body]);
}

const WMF_FIXTURE = wmfRectFixture();

// The canonical QR bytes (the standalone PNG rendering of a version 1
// "HELLO WORLD" symbol from eikomatrix_qr::encode / to_png with default
// options).
const QR_PNG_BASE64 =
  "iVBORw0KGgoAAAANSUhEUgAAAHQAAAB0CAYAAABUmhYnAAACw0lEQVR4nO2ZUW7FIAwEc/9Lu/8gPXe1xiHWjMQXsLaZSK3aJ2AUT8AoEDoMhA4DocNA6DAQOgyEDgOhw0DoMBA6DIQOA6HDQOgwEDoMhA7DFvo8T+ty+3P3b5tv6zdMbh84u6/u3zbf1m+Y3D5wdl/dv22+rd8wuX3g7L66f9t8W79hUt2Qmv/2B+GC0GQfoW4AQi0Qmuwj1A04/OCnhVTvd8+35YUJQhGKUCFfBaEIXQIQilCE/j9fBaEIXQIQitDKgW+rj1CEIvTm+ghF6LeEdue7D+zWV0GoeB6hagBCLRAqnkeoGiA+oLuy+qf3u+dTQai43z2fCkLF/e75VBAq7nfPp1L/Ux5eBaHDQOgwEDqM9j/OV+93n3+7XpofJghFaOl+9/m366X5YYLQYUK3wOexlluv+vzpvPJ+ohiE9t7f8qIYhPbe3/KiGIT23t/yohlXuPuBVH8A1R+oC0LFftV5ukGo2K86TzcIFftV5+nm9X9wZ3lqvep+q/s7LRyhCF0CEFqa74JQhCaBhx+4+sGr+zvdT9pvFIPQs/2k/UYxCD3bT9pvFIPQs/2k/cbHOf1gp+8jdAGhS158HIQuefFxELrkhYn6S4O7qlHzVUGn+9/qhwlCf+8jFKEWCEXoEnD5g7v9qXndArf6YYLQ3+e7QWhxHkKL8xHqBogDVj+QK7C6f3e5IBShS0Dxg1Tnd/ePUIQi1OnPrVfdTzUIDa0eQhFaej/NDxOEev1UM/6XIrdedb/u+TQvTBCq9eueT/PCBKFav+75NC9MEKr1655P88KkuqHT+a4wNV+t74JQhC4BCP2Zr9Z3QShClwDxgdyl1s/Ou/O4IFSsn51353FBqFg/O+/O44JQsX523p3H5TqhcBcIHQZCh4HQYSB0GAgdBkKHgdBhIHQYCB0GQoeB0GEgdBgIHQZCh4HQYfwBKmMBOVaWU8EAAAAASUVORK5CYII=";
const QR_PNG = new Uint8Array(Buffer.from(QR_PNG_BASE64, "base64"));

// ---------------------------------------------------------------------------
// Package / wasm size report.
// ---------------------------------------------------------------------------

const wasmPath = entry.replace(/\.js$/, "_bg.wasm");
const wasmSize = fs.existsSync(wasmPath) ? fs.statSync(wasmPath).size : null;

console.log("# claricle-wasm Node smoke test");
console.log(`# node: ${process.version}`);
console.log(`# package entry: ${entry}`);
console.log(
  `# wasm: ${wasmPath} ${wasmSize === null ? "(missing)" : `(${wasmSize} bytes, ${(wasmSize / (1024 * 1024)).toFixed(2)} MiB)`}`,
);

// ---------------------------------------------------------------------------
// Fixture map: one valid source document per hub format.
// ---------------------------------------------------------------------------

let fixture;
try {
  const svg = utf8(SIMPLE_SVG);
  const cgm = CGM_FILL_FIXTURE;
  const ps = utf8(SIMPLE_PS);
  const emf = convert(svg, "svg", "emf").bytes;
  const png = convert(svg, "svg", "png").bytes;
  const dib = convert(png, "png", "dib").bytes;
  const jpeg = convert(png, "png", "jpeg").bytes;
  const webp = convert(png, "png", "webp").bytes;
  const tiff = convert(png, "png", "tiff").bytes;
  const gif = convert(png, "png", "gif").bytes;
  const bmp = convert(png, "png", "bmp").bytes;
  const avif = convert(png, "png", "avif").bytes;
  const jxl = convert(png, "png", "jxl").bytes;
  const heic = convert(png, "png", "heic").bytes;
  const psd = convert(png, "png", "psd").bytes;
  const pnm = convert(png, "png", "pnm").bytes;
  const tga = convert(png, "png", "tga").bytes;
  const qoi = convert(png, "png", "qoi").bytes;
  const dds = convert(png, "png", "dds").bytes;
  const pdf = convert(cgm, "cgm", "pdf").bytes;
  fixture = {
    svg,
    emf,
    cgm,
    pdf,
    ps,
    wmf: WMF_FIXTURE,
    png,
    dib,
    jpeg,
    webp,
    tiff,
    gif,
    bmp,
    avif,
    jxl,
    heic,
    psd,
    pnm,
    tga,
    qoi,
    dds,
    qr: QR_PNG,
  };
  record(
    true,
    "fixtures prepare one source document per format",
    Object.entries(fixture)
      .map(([name, bytes]) => `${name}=${bytes.length}`)
      .join(" "),
  );
} catch (error) {
  record(false, "fixtures prepare one source document per format", error && error.message ? error.message : String(error));
  console.log(`SUMMARY ${passed} passed, ${failed} failed`);
  process.exit(1);
}

// ---------------------------------------------------------------------------
// Named surface checks.
// ---------------------------------------------------------------------------

check("formats returns the hub formats in canonical order", () => {
  const got = formats();
  must(Array.isArray(got), `formats() returned ${typeof got}`);
  const expected = [
    "svg",
    "emf",
    "cgm",
    "pdf",
    "ps",
    "wmf",
    "png",
    "dib",
    "jpeg",
    "webp",
    "tiff",
    "gif",
    "bmp",
    "avif",
    "jxl",
    "heic",
    "psd",
    "pnm",
    "tga",
    "qoi",
    "dds",
    "qr",
  ];
  must(
    got.length === expected.length && expected.every((name, index) => got[index] === name),
    `got ${JSON.stringify(got)}`,
  );
  return got.join(",");
});

check("supports answers the full 22x22 matrix", () => {
  const names = formats();
  let supported = 0;
  let unsupported = 0;
  for (const from of names) {
    for (const to of names) {
      const expected = from !== to;
      const got = supports(from, to);
      must(got === expected, `supports(${from}, ${to}) = ${got}, expected ${expected}`);
      if (got) supported += 1;
      else unsupported += 1;
    }
  }
  must(supported === 462, `expected 462 supported pairs, got ${supported}`);
  must(unsupported === 22, `expected 22 unsupported pairs, got ${unsupported}`);
  must(supports("SVG", " PNG ") === true, "format names must match case-insensitively");
  must(supports("png", "svg") === true, "raster -> vector tracing must be wired");
  must(supports("png", "dib") === true, "png -> dib must be wired");
  must(supports("png", "jpeg") === true, "png -> jpeg must be wired");
  must(supports("jpeg", "svg") === true, "jpeg -> svg tracing must be wired");
  must(supports("webp", "tiff") === true, "webp -> tiff must be wired");
  must(supports("gif", "bmp") === true, "gif -> bmp must be wired");
  must(supports("qr", "jpeg") === true, "qr -> jpeg must be wired");
  must(supports("jpeg", "qr") === true, "jpeg -> qr must be wired");
  must(supports("jpeg", "jpeg") === false, "same-format jpeg must be unsupported");
  must(supports("png", "avif") === true, "png -> avif must be wired");
  must(supports("avif", "svg") === true, "avif -> svg tracing must be wired");
  must(supports("svg", "jxl") === true, "svg -> jxl must be wired");
  must(supports("jxl", "heic") === true, "jxl -> heic must be wired");
  must(supports("heic", "qr") === true, "heic -> qr must be wired");
  must(supports("qr", "avif") === true, "qr -> avif must be wired");
  must(supports("avif", "avif") === false, "same-format avif must be unsupported");
  must(supports("jxl", "wmf") === true, "jxl -> wmf must be wired (WMF writer)");
  must(supports("heic", "wmf") === true, "heic -> wmf must be wired (WMF writer)");
  must(supports("psd", "png") === true, "psd -> png must be wired");
  must(supports("png", "psd") === true, "png -> psd must be wired");
  must(supports("psd", "svg") === true, "psd -> svg tracing must be wired");
  must(supports("svg", "psd") === true, "svg -> psd rasterization must be wired");
  must(supports("psd", "qr") === true, "psd -> qr must be wired");
  must(supports("qr", "psd") === true, "qr -> psd must be wired");
  must(supports("psd", "psd") === false, "same-format psd must be unsupported");
  must(supports("psd", "wmf") === true, "psd -> wmf must be wired (WMF writer)");
  must(supports("wmf", "svg") === true, "wmf -> svg must be wired");
  must(supports("svg", "wmf") === true, "svg -> wmf must be wired (WMF writer)");
  must(supports("wmf", "wmf") === false, "same-format wmf must be unsupported");
  for (const format of ["pnm", "tga", "qoi", "dds"]) {
    must(supports("png", format) === true, `png -> ${format} must be wired`);
    must(supports(format, "png") === true, `${format} -> png must be wired`);
    must(supports(format, "svg") === true, `${format} -> svg tracing must be wired`);
    must(supports("svg", format) === true, `svg -> ${format} rasterization must be wired`);
    must(supports(format, "qr") === true, `${format} -> qr must be wired`);
    must(supports("qr", format) === true, `qr -> ${format} must be wired`);
    must(supports(format, format) === false, `same-format ${format} must be unsupported`);
    must(supports(format, "wmf") === true, `${format} -> wmf must be wired`);
    must(supports("wmf", format) === true, `wmf -> ${format} must be wired`);
  }
  return `${supported} supported, ${unsupported} unsupported`;
});

check("svg -> jpeg is lossy and jpeg -> png carries the decode loss", () => {
  const jpeg = convert(fixture.svg, "svg", "jpeg");
  assertLossShape(jpeg.loss, "svg -> jpeg");
  must(jpeg.loss.faithful === false, "expected a loud loss report");
  for (const code of ["alpha_dropped", "chroma_subsampling", "lossy_compression"]) {
    must(
      jpeg.loss.entries.some((entry) => entry.code === code),
      `expected ${code}, got ${JSON.stringify(jpeg.loss.entries)}`,
    );
  }
  const png = convert(jpeg.bytes, "jpeg", "png");
  must(startsWithBytes(png.bytes, PNG_SIGNATURE), "missing PNG signature");
  assertLossShape(png.loss, "jpeg -> png");
  must(png.loss.faithful === false, "jpeg decode loss must compose into the conversion report");
  must(
    png.loss.entries.some((entry) => entry.code === "lossy_compression"),
    `expected lossy_compression, got ${JSON.stringify(png.loss.entries)}`,
  );
  return `jpeg=${jpeg.bytes.length} bytes, png loss codes: ${lossCodes(png.loss)}`;
});

check("svg -> webp/tiff/gif/bmp are faithful and decode back to png", () => {
  for (const format of ["webp", "tiff", "gif", "bmp"]) {
    const encoded = convert(fixture.svg, "svg", format);
    assertLossShape(encoded.loss, `svg -> ${format}`);
    must(encoded.loss.faithful === true, `svg -> ${format} is not faithful: ${JSON.stringify(encoded.loss)}`);
    const png = convert(encoded.bytes, format, "png");
    must(startsWithBytes(png.bytes, PNG_SIGNATURE), `${format} -> png missing PNG signature`);
    assertLossShape(png.loss, `${format} -> png`);
    must(png.loss.faithful === true, `${format} -> png is not faithful: ${JSON.stringify(png.loss)}`);
  }
  return "4 lossless codecs round-tripped";
});

check("svg -> pnm/tga/qoi/dds are lossless and decode back to png", () => {
  for (const format of ["pnm", "tga", "qoi", "dds"]) {
    const encoded = convert(fixture.svg, "svg", format);
    assertLossShape(encoded.loss, `svg -> ${format}`);
    must(
      encoded.loss.faithful === true,
      `svg -> ${format} is not faithful: ${JSON.stringify(encoded.loss)}`,
    );
    const png = convert(encoded.bytes, format, "png");
    must(startsWithBytes(png.bytes, PNG_SIGNATURE), `${format} -> png missing PNG signature`);
    assertLossShape(png.loss, `${format} -> png`);
    must(
      png.loss.faithful === true,
      `${format} -> png is not faithful: ${JSON.stringify(png.loss)}`,
    );
    const svg = convert(encoded.bytes, format, "svg");
    must(new TextDecoder().decode(svg.bytes).includes("<svg"), `${format} -> svg is not SVG`);
  }
  return "4 lossless codecs round-tripped";
});

check("svg -> jxl is faithful and svg -> avif/heic are lossy and decode back to png", () => {
  const jxl = convert(fixture.svg, "svg", "jxl");
  assertLossShape(jxl.loss, "svg -> jxl");
  must(jxl.loss.faithful === true, `svg -> jxl is not faithful: ${JSON.stringify(jxl.loss)}`);
  const jxlPng = convert(jxl.bytes, "jxl", "png");
  must(startsWithBytes(jxlPng.bytes, PNG_SIGNATURE), "jxl -> png missing PNG signature");
  must(jxlPng.loss.faithful === true, `jxl -> png is not faithful: ${JSON.stringify(jxlPng.loss)}`);
  for (const format of ["avif", "heic"]) {
    const encoded = convert(fixture.svg, "svg", format);
    assertLossShape(encoded.loss, `svg -> ${format}`);
    must(encoded.loss.faithful === false, `svg -> ${format} must be loud`);
    must(
      encoded.loss.entries.some((entry) => entry.code === "lossy_compression"),
      `expected lossy_compression, got ${JSON.stringify(encoded.loss.entries)}`,
    );
    const png = convert(encoded.bytes, format, "png");
    must(startsWithBytes(png.bytes, PNG_SIGNATURE), `${format} -> png missing PNG signature`);
    assertLossShape(png.loss, `${format} -> png`);
    must(png.loss.faithful === false, `${format} -> png decode loss must compose`);
    must(
      png.loss.entries.some((entry) => entry.code === "lossy_compression"),
      `expected lossy_compression, got ${JSON.stringify(png.loss.entries)}`,
    );
  }
  return "jxl lossless, avif/heic lossy";
});

check("svg -> png rasterizes and reports a faithful loss", () => {
  const result = convert(fixture.svg, "svg", "png");
  must(result.bytes instanceof Uint8Array, "bytes is not a Uint8Array");
  must(startsWithBytes(result.bytes, PNG_SIGNATURE), "missing PNG signature");
  const size = pngSize(result.bytes);
  must(size.width === 10 && size.height === 10, `got ${size.width}x${size.height}`);
  assertLossShape(result.loss, "svg -> png");
  must(result.loss.faithful === true, `loss is not faithful: ${JSON.stringify(result.loss)}`);
  return `${result.bytes.length} bytes, ${size.width}x${size.height} PNG`;
});

check("png -> svg traces the raster back to vector", () => {
  const result = convert(fixture.png, "png", "svg");
  assertLossShape(result.loss, "png -> svg");
  const svg = new TextDecoder().decode(result.bytes);
  must(svg.includes("<svg"), "output is not SVG");
  must(svg.toUpperCase().includes("#FF0000"), "traced SVG lost the red fill");
  must(result.loss.faithful === true, `trace is not faithful: ${JSON.stringify(result.loss)}`);
  return `${result.bytes.length} bytes, faithful=${result.loss.faithful}`;
});

check("png -> dib encodes a DIB", () => {
  const result = convert(fixture.png, "png", "dib");
  must(result.bytes instanceof Uint8Array && result.bytes.length > 4, "empty DIB");
  must(
    result.bytes[0] === 40 && result.bytes[1] === 0 && result.bytes[2] === 0 && result.bytes[3] === 0,
    "BITMAPINFOHEADER biSize is not 40",
  );
  assertLossShape(result.loss, "png -> dib");
  must(result.loss.faithful === true, `png -> dib loss is not faithful: ${JSON.stringify(result.loss)}`);
  return `${result.bytes.length} bytes`;
});

check("dib -> png encodes a PNG", () => {
  const result = convert(fixture.dib, "dib", "png");
  must(startsWithBytes(result.bytes, PNG_SIGNATURE), "missing PNG signature");
  const size = pngSize(result.bytes);
  must(size.width === 10 && size.height === 10, `got ${size.width}x${size.height}`);
  assertLossShape(result.loss, "dib -> png");
  must(result.loss.faithful === true, `dib -> png loss is not faithful: ${JSON.stringify(result.loss)}`);
  return `${result.bytes.length} bytes`;
});

check("svg -> emf produces an EMF container", () => {
  const result = convert(fixture.svg, "svg", "emf");
  must(
    result.bytes[0] === 1 && result.bytes[1] === 0 && result.bytes[2] === 0 && result.bytes[3] === 0,
    "EMF header record type is not 1",
  );
  must(latin1(result.bytes, 40, 4) === " EMF", "missing EMF signature at offset 40");
  assertLossShape(result.loss, "svg -> emf");
  must(result.loss.faithful === true, `svg -> emf loss is not faithful: ${JSON.stringify(result.loss)}`);
  return `${result.bytes.length} bytes`;
});

check("pdf -> svg converts a PDF page", () => {
  const result = convert(fixture.pdf, "pdf", "svg");
  assertLossShape(result.loss, "pdf -> svg");
  const svg = new TextDecoder().decode(result.bytes);
  must(svg.startsWith("<?xml") && svg.includes("<svg"), "output is not SVG");
  return `${result.bytes.length} bytes, faithful=${result.loss.faithful}`;
});

check("pdf -> png rasterizes a PDF page", () => {
  const result = convert(fixture.pdf, "pdf", "png");
  must(startsWithBytes(result.bytes, PNG_SIGNATURE), "missing PNG signature");
  const size = pngSize(result.bytes);
  must(size.width > 0 && size.height > 0, `got ${size.width}x${size.height}`);
  assertLossShape(result.loss, "pdf -> png");
  return `${result.bytes.length} bytes, ${size.width}x${size.height}, faithful=${result.loss.faithful}`;
});

check("convertPage selects a page of a multi-page PDF", () => {
  const pdf = twoPagePdf();
  const page0 = convertPage(pdf, "pdf", "svg", 0);
  const page1 = convertPage(pdf, "pdf", "svg", 1);
  const first = convert(pdf, "pdf", "svg");
  must(bytesEqual(page0.bytes, first.bytes), "page 0 must match convert()");
  assertLossShape(page0.loss, "convertPage pdf page 0");
  assertLossShape(page1.loss, "convertPage pdf page 1");
  must(!bytesEqual(page1.bytes, page0.bytes), "page 1 must differ from page 0");
  const text0 = new TextDecoder().decode(page0.bytes);
  const text1 = new TextDecoder().decode(page1.bytes);
  must(
    text0.includes("#FF0000") && !text0.includes("#0000FF"),
    "page 0 should draw the red rectangle",
  );
  must(
    text1.includes("#0000FF") && !text1.includes("#FF0000"),
    "page 1 should draw the blue rectangle",
  );
  const png0 = convertPage(pdf, "pdf", "png", 0);
  const png1 = convertPage(pdf, "pdf", "png", 1);
  must(startsWithBytes(png0.bytes, PNG_SIGNATURE), "page 0 PNG signature missing");
  must(startsWithBytes(png1.bytes, PNG_SIGNATURE), "page 1 PNG signature missing");
  must(!bytesEqual(png0.bytes, png1.bytes), "PDF page rasterizations must differ");
  return `page0=${page0.bytes.length} page1=${page1.bytes.length} bytes`;
});

check("convertPage rejects out-of-range and non-PDF page selection", () => {
  const pdf = twoPagePdf();
  const outOfRange = expectError(
    () => convertPage(pdf, "pdf", "svg", 2),
    { name: "ProjectionError", kind: "projection", class: "ProjectionError" },
    "convertPage pdf page 2",
  );
  assertLossShape(outOfRange.loss, "convertPage pdf page 2 error.loss");
  must(outOfRange.loss.faithful === false, "out-of-range loss must be loud");
  must(
    outOfRange.loss.entries.length === 1 &&
      outOfRange.loss.entries[0].code === "page-out-of-range",
    `expected page-out-of-range, got ${JSON.stringify(outOfRange.loss.entries)}`,
  );
  const detail = outOfRange.loss.entries[0].detail;
  must(
    detail.includes("page 2") && detail.includes("2 page(s)"),
    `detail should name the page and count: ${detail}`,
  );
  must(outOfRange.bytes === undefined, "an out-of-range page must not return output bytes");

  const nonPdfPage0 = convertPage(fixture.svg, "svg", "png", 0);
  const nonPdfDefault = convert(fixture.svg, "svg", "png");
  must(bytesEqual(nonPdfPage0.bytes, nonPdfDefault.bytes), "non-PDF page 0 must equal convert()");
  const unsupported = expectError(
    () => convertPage(fixture.svg, "svg", "png", 1),
    { name: "ProjectionError", kind: "projection", class: "ProjectionError" },
    "convertPage svg page 1",
  );
  assertLossShape(unsupported.loss, "convertPage svg page 1 error.loss");
  must(
    unsupported.loss.entries.some((entry) => entry.code === "page-selection-unsupported"),
    `expected page-selection-unsupported, got ${JSON.stringify(unsupported.loss.entries)}`,
  );
  expectError(
    () => convertPage(fixture.svg, "webpx", "png", 0),
    { name: "ArgumentError", kind: "invalid_format", class: "ArgumentError", input: "webpx" },
    "convertPage unknown format",
  );
  return `out-of-range=${outOfRange.loss.entries[0].code}, non-pdf=${unsupported.loss.entries[0].code}`;
});

check("ps -> svg converts a PostScript page", () => {
  const result = convert(fixture.ps, "ps", "svg");
  assertLossShape(result.loss, "ps -> svg");
  const svg = new TextDecoder().decode(result.bytes);
  must(svg.startsWith("<?xml") && svg.includes("<svg"), "output is not SVG");
  must(result.loss.faithful === true, `ps -> svg is not faithful: ${JSON.stringify(result.loss)}`);
  return `${result.bytes.length} bytes, faithful=${result.loss.faithful}`;
});

check("eps -> svg converts an EPS document", () => {
  const result = convert(utf8(SIMPLE_EPS), "ps", "svg");
  assertLossShape(result.loss, "eps -> svg");
  const svg = new TextDecoder().decode(result.bytes);
  must(svg.startsWith("<?xml") && svg.includes("<svg"), "output is not SVG");
  return `${result.bytes.length} bytes, faithful=${result.loss.faithful}`;
});

check("ps -> png rasterizes a PostScript page", () => {
  const result = convert(fixture.ps, "ps", "png");
  must(startsWithBytes(result.bytes, PNG_SIGNATURE), "missing PNG signature");
  const size = pngSize(result.bytes);
  must(size.width === 100 && size.height === 100, `got ${size.width}x${size.height}`);
  assertLossShape(result.loss, "ps -> png");
  must(result.loss.faithful === true, `ps -> png is not faithful: ${JSON.stringify(result.loss)}`);
  return `${result.bytes.length} bytes, ${size.width}x${size.height}`;
});

check("cgm -> svg converts a CGM metafile", () => {
  const result = convert(fixture.cgm, "cgm", "svg");
  assertLossShape(result.loss, "cgm -> svg");
  const svg = new TextDecoder().decode(result.bytes);
  must(svg.startsWith("<?xml") && svg.includes("<svg"), "output is not SVG");
  must(result.loss.faithful === true, `cgm -> svg is not faithful: ${JSON.stringify(result.loss)}`);
  return `${result.bytes.length} bytes, faithful=${result.loss.faithful}`;
});

check("wmf -> svg converts a WMF metafile", () => {
  const result = convert(fixture.wmf, "wmf", "svg");
  assertLossShape(result.loss, "wmf -> svg");
  const svg = new TextDecoder().decode(result.bytes);
  must(svg.startsWith("<?xml") && svg.includes("<svg"), "output is not SVG");
  must(result.loss.faithful === true, `wmf -> svg is not faithful: ${JSON.stringify(result.loss)}`);
  return `${result.bytes.length} bytes, faithful=${result.loss.faithful}`;
});

check("wmf -> png rasterizes a WMF metafile", () => {
  const result = convert(fixture.wmf, "wmf", "png");
  must(startsWithBytes(result.bytes, PNG_SIGNATURE), "missing PNG signature");
  const size = pngSize(result.bytes);
  must(size.width === 60 && size.height === 40, `got ${size.width}x${size.height}`);
  assertLossShape(result.loss, "wmf -> png");
  must(result.loss.faithful === true, `wmf -> png is not faithful: ${JSON.stringify(result.loss)}`);
  return `${result.bytes.length} bytes, ${size.width}x${size.height}`;
});

check("svg -> wmf encodes a placeable WMF and wmf -> wmf stays unsupported", () => {
  const result = convert(fixture.svg, "svg", "wmf");
  assertLossShape(result.loss, "svg -> wmf");
  must(result.bytes.length > 22, "WMF output is too short");
  must(
    result.bytes[0] === 0xd7 &&
      result.bytes[1] === 0xcd &&
      result.bytes[2] === 0xc6 &&
      result.bytes[3] === 0x9a,
    "missing placeable WMF key",
  );
  expectError(
    () => convert(fixture.wmf, "wmf", "wmf"),
    { name: "UnsupportedConversion", kind: "unsupported", class: "UnsupportedConversion", from: "wmf", to: "wmf" },
    "wmf -> wmf",
  );
  return `${result.bytes.length} bytes, faithful=${result.loss.faithful}`;
});

check("convertWithOptions resizes and sets the rasterization background", () => {
  const resized = convertWithOptions(fixture.svg, "svg", "png", {
    resize: { scale: 2 },
    background: [255, 255, 255, 255],
  });
  assertLossShape(resized.loss, "convertWithOptions svg -> png");
  must(startsWithBytes(resized.bytes, PNG_SIGNATURE), "missing PNG signature");
  const size = pngSize(resized.bytes);
  must(size.width === 20 && size.height === 20, `got ${size.width}x${size.height}`);
  must(
    resized.loss.entries.some((entry) => entry.code === "precision_reduced"),
    `expected precision_reduced, got ${JSON.stringify(resized.loss.entries)}`,
  );
  const plain = convert(fixture.svg, "svg", "png");
  must(!bytesEqual(resized.bytes, plain.bytes), "options must change the output");
  const withDefault = convertWithOptions(fixture.svg, "svg", "png", {});
  must(bytesEqual(withDefault.bytes, plain.bytes), "{} options must equal convert()");
  const traced = convertWithOptions(fixture.png, "png", "svg", {
    tracing: { mode: "black-and-white" },
  });
  must(new TextDecoder().decode(traced.bytes).includes("<svg"), "tracing preset output is not SVG");
  expectError(
    () => convertWithOptions(fixture.svg, "svg", "png", { resize: { scale: 0 } }),
    { name: "ArgumentError", kind: "invalid_option", class: "ArgumentError" },
    "convertWithOptions invalid scale",
  );
  return `${resized.bytes.length} bytes, ${size.width}x${size.height}`;
});

check("convertPageWithOptions applies options to the selected PDF page", () => {
  const pdf = twoPagePdf();
  const styled = convertPageWithOptions(pdf, "pdf", "png", 1, { resize: { scale: 0.5 } });
  assertLossShape(styled.loss, "convertPageWithOptions pdf -> png page 1");
  const size = pngSize(styled.bytes);
  must(size.width === 50 && size.height === 50, `got ${size.width}x${size.height}`);
  const page0 = convertPageWithOptions(pdf, "pdf", "svg", 0, {});
  const page0Default = convertPage(pdf, "pdf", "svg", 0);
  must(bytesEqual(page0.bytes, page0Default.bytes), "page 0 with {} equals convertPage");
  const page1Default = convertPageWithOptions(pdf, "pdf", "svg", 1, {});
  const page1Plain = convertPage(pdf, "pdf", "svg", 1);
  must(bytesEqual(page1Default.bytes, page1Plain.bytes), "page 1 with {} equals convertPage");
  return `${styled.bytes.length} bytes, ${size.width}x${size.height}`;
});

check("qr -> svg projects the QR symbol", () => {
  const result = convert(fixture.qr, "qr", "svg");
  assertLossShape(result.loss, "qr -> svg");
  const svg = new TextDecoder().decode(result.bytes);
  must(svg.includes("<svg"), "output is not SVG");
  must(result.loss.faithful === true, `qr -> svg is not faithful: ${JSON.stringify(result.loss)}`);
  return `${result.bytes.length} bytes, faithful=${result.loss.faithful}`;
});

check("qr -> svg -> qr round-trips the symbol through the drawing model", () => {
  const firstSvg = convert(fixture.qr, "qr", "svg").bytes;
  const back = convert(firstSvg, "svg", "qr");
  assertLossShape(back.loss, "svg -> qr");
  must(back.loss.faithful === true, `svg -> qr is not faithful: ${JSON.stringify(back.loss)}`);
  must(startsWithBytes(back.bytes, PNG_SIGNATURE), "svg -> qr output is not a PNG");
  const size = pngSize(back.bytes);
  must(size.width === 116 && size.height === 116, `got ${size.width}x${size.height}`);
  // The recovered symbol draws identically and re-encodes idempotently. (The
  // compressed IDAT bytes may differ from the fixture's: deflate output is
  // not guaranteed identical across zlib backends.)
  const secondSvg = convert(back.bytes, "qr", "svg").bytes;
  must(bytesEqual(secondSvg, firstSvg), "qr -> svg -> qr changed the symbol drawing");
  const canonical = convert(secondSvg, "svg", "qr").bytes;
  must(bytesEqual(canonical, back.bytes), "canonical QR bytes are not idempotent");
  return `${back.bytes.length} bytes, ${size.width}x${size.height}, same drawing`;
});

check("svg -> pdf returns bytes with a loud loss report", () => {
  const result = convert(fixture.svg, "svg", "pdf");
  must(startsWithBytes(result.bytes, utf8("%PDF-")), "missing PDF header");
  assertLossShape(result.loss, "svg -> pdf");
  must(result.loss.faithful === false, "expected a loud loss report");
  must(
    result.loss.entries.some((entry) => entry.code === "run-device-paint"),
    `expected run-device-paint, got ${JSON.stringify(result.loss.entries)}`,
  );
  return `${result.bytes.length} bytes, loss codes: ${lossCodes(result.loss)}`;
});

check("conform(pdf, 'pdf') returns the structural diagnostics-v1 report", () => {
  const report = conform(fixture.pdf, "pdf");
  must(report !== null && typeof report === "object", "report is not an object");
  must(report.schema_version === 1, `schema_version is ${report.schema_version}`);
  must(typeof report.valid === "boolean", "valid is not a boolean");
  must(report.profile && report.profile.id === "structural", `profile ${JSON.stringify(report.profile)}`);
  must(Array.isArray(report.diagnostics), "diagnostics is not an array");
  must(report.summary && typeof report.summary.errors === "number", "summary.errors is missing");
  must(report.valid === true, `expected a valid structural report, got diagnostics ${JSON.stringify(report.diagnostics)}`);
  return `profile=${report.profile.id}, valid=${report.valid}, diagnostics=${report.diagnostics.length}, errors=${report.summary.errors}`;
});

check("conform(pdf, 'pdf', 'pdfa4') returns the pdf-a-4 report", () => {
  const report = conform(fixture.pdf, "pdf", "pdfa4");
  must(report.schema_version === 1, `schema_version is ${report.schema_version}`);
  must(typeof report.valid === "boolean", "valid is not a boolean");
  must(report.profile && report.profile.id === "pdf-a-4", `profile ${JSON.stringify(report.profile)}`);
  must(Array.isArray(report.diagnostics), "diagnostics is not an array");
  must(report.diagnostics.length > 0, "expected pdfa4 diagnostics on a plain PDF");
  must(
    report.diagnostics.every(
      (diagnostic) =>
        typeof diagnostic.kind === "string" &&
        typeof diagnostic.requirement_id === "string" &&
        typeof diagnostic.message === "string",
    ),
    `diagnostics do not carry kind/requirement_id/message: ${JSON.stringify(report.diagnostics[0])}`,
  );
  must(
    report.diagnostics.some((diagnostic) => diagnostic.kind.startsWith("PDFA4-")),
    `expected a PDFA4-* diagnostic, got ${JSON.stringify(report.diagnostics.map((diagnostic) => diagnostic.kind))}`,
  );
  must(report.summary && typeof report.summary.errors === "number", "summary.errors is missing");
  must(report.valid === false, "a plain PDF must not pass the pdf-a-4 profile");
  return `profile=${report.profile.id}, valid=${report.valid}, diagnostics=${report.diagnostics.length}, errors=${report.summary.errors}`;
});

check("conform(cgm, 'cgm') returns the webcgm21 report", () => {
  const report = conform(fixture.cgm, "cgm");
  must(report.schema_version === 1, `schema_version is ${report.schema_version}`);
  must(Array.isArray(report.diagnostics), "diagnostics is not an array");
  return `profile=${report.profile && report.profile.id}, diagnostics=${report.diagnostics.length}`;
});

check("conform(ps, 'ps') returns the PostScript language-level report", () => {
  const report = conform(fixture.ps, "ps");
  must(report.schema_version === 1, `schema_version is ${report.schema_version}`);
  must(report.producer && report.producer.name === "eikogram-ps", `producer ${JSON.stringify(report.producer)}`);
  must(report.profile && report.profile.id === "postscript-level-3", `profile ${JSON.stringify(report.profile)}`);
  must(report.valid === true, `expected a valid PostScript report, got ${JSON.stringify(report.diagnostics)}`);
  const named = conform(fixture.ps, "ps", "postscript-level-1");
  must(named.profile && named.profile.id === "postscript-level-1", `profile ${JSON.stringify(named.profile)}`);
  return `profile=${report.profile.id}, valid=${report.valid}`;
});

check("conform(svg, 'svg') returns the svg_2_secure_static report", () => {
  const report = conform(fixture.svg, "svg");
  must(report.schema_version === 1, `schema_version is ${report.schema_version}`);
  must(report.producer && report.producer.name === "eikogram-svg", `producer ${JSON.stringify(report.producer)}`);
  must(
    report.profile && report.profile.id === "svg_2_secure_static",
    `profile ${JSON.stringify(report.profile)}`,
  );
  must(
    report.valid === true,
    `expected a valid SVG report, got ${JSON.stringify(report.diagnostics)}`,
  );
  const alias = conform(fixture.svg, "svg", "svg-secure-static");
  must(
    alias.profile && alias.profile.id === "svg_2_secure_static",
    `alias profile ${JSON.stringify(alias.profile)}`,
  );
  return `profile=${report.profile.id}, valid=${report.valid}`;
});

check("conform(svg, 'svg') flags a script element", () => {
  const scripted = utf8(
    '<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">' +
      "<script>alert(1)</script></svg>",
  );
  const report = conform(scripted, "svg");
  must(report.valid === false, "expected the script element to be flagged");
  must(
    report.diagnostics.some(
      (diagnostic) =>
        diagnostic.requirement_id === "svg2.secure_static.script" &&
        diagnostic.kind === "validation",
    ),
    `expected a svg2.secure_static.script diagnostic, got ${JSON.stringify(report.diagnostics)}`,
  );
  return `profile=${report.profile.id}, diagnostics=${report.diagnostics.length}`;
});

check("conform(png, 'png') returns the png-1.2 report", () => {
  const report = conform(fixture.png, "png");
  must(report.schema_version === 1, `schema_version is ${report.schema_version}`);
  must(
    report.producer && report.producer.name === "claricle",
    `producer ${JSON.stringify(report.producer)}`,
  );
  must(
    report.profile && report.profile.id === "png-1.2",
    `profile ${JSON.stringify(report.profile)}`,
  );
  must(Array.isArray(report.diagnostics), "diagnostics is not an array");
  must(
    report.valid === true,
    `expected a valid PNG report, got ${JSON.stringify(report.diagnostics)}`,
  );
  for (const alias of ["png", "png-1.2", "png1"]) {
    const named = conform(fixture.png, "png", alias);
    must(
      named.profile && named.profile.id === "png-1.2",
      `alias ${alias} profile ${JSON.stringify(named.profile)}`,
    );
  }
  return `profile=${report.profile.id}, valid=${report.valid}`;
});

check("conform(png, 'png') flags a corrupted IHDR CRC", () => {
  const corrupt = new Uint8Array(fixture.png);
  corrupt[29] ^= 0xff; // first CRC byte of the IHDR chunk that starts at offset 8
  const report = conform(corrupt, "png");
  must(report.valid === false, "expected the corrupted CRC to be flagged");
  must(
    report.diagnostics.some(
      (diagnostic) =>
        diagnostic.requirement_id === "png.IHDR.crc" && diagnostic.kind === "integrity",
    ),
    `expected a png.IHDR.crc diagnostic, got ${JSON.stringify(report.diagnostics)}`,
  );
  return `profile=${report.profile.id}, diagnostics=${report.diagnostics.length}`;
});

check("conform(emf, 'emf') returns the EMF structural report", () => {
  const report = conform(fixture.emf, "emf");
  must(report.schema_version === 1, `schema_version is ${report.schema_version}`);
  must(
    report.producer && report.producer.name === "claricle",
    `producer ${JSON.stringify(report.producer)}`,
  );
  must(report.profile && report.profile.id === "emf", `profile ${JSON.stringify(report.profile)}`);
  must(Array.isArray(report.diagnostics), "diagnostics is not an array");
  // The hub writer writes the producer's zero Bytes placeholder: the
  // structural profile flags it and the tolerant profile warns.
  must(
    report.valid === false,
    `expected the zero Bytes placeholder to be flagged, got ${JSON.stringify(report.diagnostics)}`,
  );
  must(
    report.diagnostics.some((diagnostic) => diagnostic.requirement_id === "emf.header.bytes"),
    `expected an emf.header.bytes diagnostic, got ${JSON.stringify(report.diagnostics)}`,
  );
  const tolerant = conform(fixture.emf, "emf", "emf-tolerant");
  must(
    tolerant.profile && tolerant.profile.id === "emf-tolerant",
    `profile ${JSON.stringify(tolerant.profile)}`,
  );
  must(
    tolerant.valid === true,
    `expected a valid tolerant report, got ${JSON.stringify(tolerant.diagnostics)}`,
  );
  const strict = conform(fixture.emf, "emf", "emf-strict");
  must(
    strict.profile && strict.profile.id === "emf-strict",
    `profile ${JSON.stringify(strict.profile)}`,
  );
  must(strict.valid === false, "expected the strict profile to flag the zero Bytes placeholder");
  return `profile=${report.profile.id}, diagnostics=${report.diagnostics.length}`;
});

check("conform(emf, 'emf') flags a corrupted RecordSignature", () => {
  const corrupt = new Uint8Array(fixture.emf);
  corrupt[40] ^= 0xff;
  const report = conform(corrupt, "emf");
  must(report.valid === false, "expected the corrupted signature to be flagged");
  must(
    report.diagnostics.some(
      (diagnostic) =>
        diagnostic.requirement_id === "emf.header.signature" && diagnostic.kind === "signature",
    ),
    `expected an emf.header.signature diagnostic, got ${JSON.stringify(report.diagnostics)}`,
  );
  return `profile=${report.profile.id}, diagnostics=${report.diagnostics.length}`;
});

// ---------------------------------------------------------------------------
// Error mapping checks.
// ---------------------------------------------------------------------------

check("same-format conversion throws UnsupportedConversion", () => {
  const error = expectError(
    () => convert(fixture.svg, "svg", "svg"),
    {
      name: "UnsupportedConversion",
      kind: "unsupported",
      class: "UnsupportedConversion",
      from: "svg",
      to: "svg",
    },
    "svg -> svg",
  );
  must(error.message.includes("svg"), `message does not name the pair: ${error.message}`);
  return error.message;
});

check("unknown format name throws ArgumentError (invalid_format)", () => {
  const error = expectError(
    () => supports("svg", "webpx"),
    {
      name: "ArgumentError",
      kind: "invalid_format",
      class: "ArgumentError",
      input: "webpx",
    },
    "supports(svg, webpx)",
  );
  return error.message;
});

check("garbage PNG input throws DecodeError", () => {
  const error = expectError(
    () => convert(utf8("not a png at all"), "png", "dib"),
    {
      name: "DecodeError",
      kind: "decode",
      class: "DecodeError",
      format: "png",
    },
    "png -> dib garbage",
  );
  must(typeof error.detail === "string" && error.detail.length > 0, "decode error detail is missing");
  return error.message;
});

check("text rasterization throws ProjectionError carrying the loss report", () => {
  const error = expectError(
    () => convert(utf8(TEXT_SVG), "svg", "png"),
    {
      name: "ProjectionError",
      kind: "projection",
      class: "ProjectionError",
    },
    "svg text -> png",
  );
  assertLossShape(error.loss, "svg text -> png error.loss");
  must(error.loss.faithful === false, "projection loss must be loud");
  must(
    error.loss.entries.some((entry) => entry.code === "text"),
    `expected a text loss, got ${JSON.stringify(error.loss.entries)}`,
  );
  return `loss codes: ${lossCodes(error.loss)}`;
});

check("conform on a format without a Rust lens throws NoConformLens", () => {
  expectError(
    () => conform(fixture.wmf, "wmf"),
    {
      name: "NoConformLens",
      kind: "no_conform_lens",
      class: "NoConformLens",
      format: "wmf",
    },
    "conform(wmf)",
  );
  return "wmf has no Rust lens";
});

check("conform with an unknown profile throws UnknownProfile", () => {
  expectError(
    () => conform(fixture.pdf, "pdf", "not-a-profile"),
    {
      name: "UnknownProfile",
      kind: "unknown_profile",
      class: "UnknownProfile",
      format: "pdf",
      profile: "not-a-profile",
    },
    "conform(pdf, not-a-profile)",
  );
  return "not-a-profile";
});

check("conform(png, 'png', 'not-a-profile') throws UnknownProfile", () => {
  expectError(
    () => conform(fixture.png, "png", "not-a-profile"),
    {
      name: "UnknownProfile",
      kind: "unknown_profile",
      class: "UnknownProfile",
      format: "png",
      profile: "not-a-profile",
    },
    "conform(png, not-a-profile)",
  );
  return "not-a-profile";
});

check("conform on unparseable PDF bytes throws DecodeError", () => {
  expectError(
    () => conform(utf8("not a pdf"), "pdf"),
    {
      name: "DecodeError",
      kind: "decode",
      class: "DecodeError",
      format: "pdf",
    },
    "conform(not a pdf)",
  );
  return "decode";
});

check("repair fixes an SVG missing its namespace, viewBox and an illegal character", () => {
  const input =
    '<svg width="64" height="64"><text>a\u0001b</text></svg>';
  const result = repair(utf8(input), "svg");
  must(result && typeof result === "object", "repair result is not an object");
  must(result.bytes instanceof Uint8Array, "repair result bytes is not a Uint8Array");
  must(result.changed === true, "repair result changed is not true");
  must(Array.isArray(result.fixes), "repair result fixes is not an array");
  const codes = result.fixes.map((fix) => fix.code);
  must(
    codes.join(",") ===
      "svg.illegal_character_removed,svg.namespace_declaration_added,viewbox_generation",
    `unexpected repair fix codes: ${codes.join(",")}`,
  );
  for (const fix of result.fixes) {
    must(
      typeof fix.message === "string" && fix.message.length > 0,
      "repair fix message is missing",
    );
    must(
      fix.details !== null && typeof fix.details === "object",
      "repair fix details is not an object",
    );
  }
  const output = new TextDecoder().decode(result.bytes);
  must(output.includes('xmlns="http://www.w3.org/2000/svg"'), "namespace declaration not added");
  must(output.includes('viewBox="0 0 64 64"'), "viewBox not generated");
  must(output.includes("<text>ab</text>"), "illegal character not removed");
  must(!output.includes("\u0001"), "illegal character still present");
  return `codes: ${codes.join(",")}`;
});

check("repair on a conformant SVG is a no-op returning the input bytes", () => {
  const input = utf8(
    '<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" ' +
      'viewBox="0 0 16 16"><rect width="16" height="16"/></svg>',
  );
  const result = repair(input, "svg");
  must(result.changed === false, "no-op repair reported changed=true");
  must(Array.isArray(result.fixes) && result.fixes.length === 0, "no-op repair reported fixes");
  must(result.bytes instanceof Uint8Array, "no-op repair bytes is not a Uint8Array");
  must(bytesEqual(result.bytes, input), "no-op repair changed the bytes");
  return "unchanged";
});

check("repair on a non-SVG format throws NoRepair", () => {
  expectError(
    () => repair(fixture.pdf, "pdf"),
    {
      name: "NoRepair",
      kind: "no_repair",
      class: "NoRepair",
      format: "pdf",
    },
    "repair(pdf)",
  );
  return "pdf has no repair";
});

check("repair on malformed SVG throws DecodeError", () => {
  expectError(
    () => repair(utf8('<svg xmlns="http://www.w3.org/2000/svg"><rect></svg>'), "svg"),
    {
      name: "DecodeError",
      kind: "decode",
      class: "DecodeError",
      format: "svg",
    },
    "repair(malformed svg)",
  );
  return "decode";
});

// ---------------------------------------------------------------------------
// The full 22x22 conversion matrix: every supported pair must either convert
// (bytes + loss report) or refuse loudly (Error::Projection with a loud
// loss); every same-format pair must answer UnsupportedConversion.
// ---------------------------------------------------------------------------

const names = formats();
let converted = 0;
let loudRefusals = 0;
let unsupportedRefusals = 0;

for (const from of names) {
  for (const to of names) {
    const label = `matrix ${from} -> ${to}`;
    if (from === to) {
      try {
        expectError(
          () => convert(fixture[from], from, to),
          { kind: "unsupported", name: "UnsupportedConversion", from, to },
          label,
        );
        unsupportedRefusals += 1;
        record(true, label, "unsupported");
      } catch (error) {
        record(false, label, error && error.message ? error.message : String(error));
      }
      continue;
    }
    try {
      const result = convert(fixture[from], from, to);
      try {
        assertLossShape(result.loss, label);
        must(result.bytes instanceof Uint8Array && result.bytes.length > 0, "empty result bytes");
        converted += 1;
        record(true, label, `ok faithful=${result.loss.faithful} entries=${result.loss.entries.length} bytes=${result.bytes.length}`);
      } catch (shapeError) {
        record(false, label, shapeError.message);
      }
    } catch (error) {
      if (error && error.kind === "projection") {
        try {
          assertLossShape(error.loss, `${label} error.loss`);
          must(error.loss.faithful === false && error.loss.entries.length > 0, "loud refusal without a loud loss");
          loudRefusals += 1;
          record(true, label, `loud refusal codes=${lossCodes(error.loss)}`);
        } catch (shapeError) {
          record(false, label, shapeError.message);
        }
      } else {
        const detail = error && error.kind
          ? `unexpected ${error.kind}: ${error.message}`
          : error && error.message
            ? error.message
            : String(error);
        record(false, label, detail);
      }
    }
  }
}

console.log(
  `# matrix totals: ${converted} converted, ${loudRefusals} loud refusals, ${unsupportedRefusals} unsupported`,
);
console.log(`SUMMARY ${passed} passed, ${failed} failed`);
process.exitCode = failed === 0 ? 0 : 1;
