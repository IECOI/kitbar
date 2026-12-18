import zlib from "node:zlib";

function writeOctal(buf, offset, length, value) {
  const str = value.toString(8).padStart(length - 1, "0") + "\0";
  buf.write(str, offset, length, "ascii");
}

function makeHeader(name, size, mode, typeflag) {
  const header = Buffer.alloc(512, 0);
  header.write(name, 0, Math.min(100, Buffer.byteLength(name)), "utf8");
  writeOctal(header, 100, 8, mode);
  writeOctal(header, 108, 8, 0);
  writeOctal(header, 116, 8, 0);
  writeOctal(header, 124, 12, size);
  writeOctal(header, 136, 12, Math.floor(Date.now() / 1000));
  header.fill(0x20, 148, 156); // checksum placeholder
  header.write(typeflag, 156, 1, "ascii");
  header.write("ustar\0", 257, 6, "ascii");
  header.write("00", 263, 2, "ascii");

  let sum = 0;
  for (let i = 0; i < 512; i += 1) {
    sum += header[i];
  }
  const chk = sum.toString(8).padStart(6, "0") + "\0 ";
  header.write(chk, 148, 8, "ascii");
  return header;
}

/**
 * Build a deterministic `.tar.gz` buffer from an array of `{ path, content, mode }`.
 */
export function buildTarGz(entries) {
  const chunks = [];
  for (const entry of entries) {
    const contentBuf = Buffer.isBuffer(entry.content)
      ? entry.content
      : Buffer.from(entry.content, "utf8");
    const mode = entry.mode ?? 0o644;
    chunks.push(makeHeader(entry.path, contentBuf.length, mode, "0"));
    chunks.push(contentBuf);
    const rem = contentBuf.length % 512;
    if (rem !== 0) {
      chunks.push(Buffer.alloc(512 - rem, 0));
    }
  }
  chunks.push(Buffer.alloc(1024, 0)); // two zero blocks end-of-archive
  return zlib.gzipSync(Buffer.concat(chunks));
}
