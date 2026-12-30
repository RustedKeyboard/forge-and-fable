// Pure TypeScript ISO/IEC 18004 QR Code encoder (ECC Level L, Byte mode, Versions 1-20).
// Zero external dependencies; renders crisp scannable SVG QR codes for Room Codes and
// offline FF1-OFFER / FF1-ANS tokens.

// [eccCodewordsPerBlock, numBlocks] for ECC Level L, index = version (1..20)
const ECC_L_TABLE: ReadonlyArray<[number, number]> = [
  [0, 0], // unused 0
  [7, 1], // V1  (21x21, 19 data bytes)
  [10, 1], // V2  (25x25, 34 data bytes)
  [15, 1], // V3  (29x29, 55 data bytes)
  [20, 1], // V4  (33x33, 80 data bytes)
  [26, 1], // V5  (37x37, 108 data bytes)
  [18, 2], // V6  (41x41, 136 data bytes)
  [20, 2], // V7  (45x45, 156 data bytes)
  [24, 2], // V8  (49x49, 194 data bytes)
  [30, 2], // V9  (53x53, 232 data bytes)
  [18, 4], // V10 (57x57, 274 data bytes)
  [20, 4], // V11 (61x61, 324 data bytes)
  [24, 4], // V12 (65x65, 370 data bytes)
  [26, 4], // V13 (69x69, 428 data bytes)
  [30, 4], // V14 (73x73, 461 data bytes)
  [22, 6], // V15 (77x77, 523 data bytes)
  [24, 6], // V16 (81x81, 589 data bytes)
  [28, 6], // V17 (85x85, 647 data bytes)
  [30, 6], // V18 (89x89, 721 data bytes)
  [28, 7], // V19 (93x93, 795 data bytes)
  [28, 8], // V20 (97x97, 861 data bytes)
];

export interface QrMatrix {
  version: number;
  size: number;
  modules: boolean[][];
}

function gfMul(x: number, y: number): number {
  let z = 0;
  for (let i = 7; i >= 0; i--) {
    z = (z << 1) ^ ((z >>> 7) * 0x11d);
    z ^= ((y >>> i) & 1) * x;
  }
  return z & 0xff;
}

function rsGeneratorPoly(degree: number): Uint8Array {
  const result = new Uint8Array(degree);
  result[degree - 1] = 1;
  let root = 1;
  for (let i = 0; i < degree; i++) {
    for (let j = 0; j < degree; j++) {
      result[j] = gfMul(result[j], root);
      if (j + 1 < degree) {
        result[j] ^= result[j + 1];
      }
    }
    root = gfMul(root, 0x02);
  }
  return result;
}

function rsComputeRemainder(data: Uint8Array, divisor: Uint8Array): Uint8Array {
  const result = new Uint8Array(divisor.length);
  for (let i = 0; i < data.length; i++) {
    const factor = data[i] ^ result[0];
    result.copyWithin(0, 1);
    result[result.length - 1] = 0;
    for (let j = 0; j < divisor.length; j++) {
      result[j] ^= gfMul(divisor[j], factor);
    }
  }
  return result;
}

function alignmentPatternPositions(version: number): number[] {
  if (version === 1) return [];
  const size = version * 4 + 17;
  const numAlign = Math.floor(version / 7) + 2;
  const step = Math.ceil((size - 13) / (numAlign * 2 - 2)) * 2;
  const coords = [6];
  for (let pos = size - 7; coords.length < numAlign; pos -= step) {
    coords.splice(1, 0, pos);
  }
  return coords;
}

function numRawDataModules(version: number): number {
  let result = (16 * version + 128) * version + 64;
  if (version >= 2) {
    const numAlign = Math.floor(version / 7) + 2;
    result -= (25 * numAlign - 10) * numAlign - 55;
    if (version >= 7) {
      result -= 36;
    }
  }
  return result;
}

function dataCapacityBytesL(version: number): number {
  const [eccPerBlock, numBlocks] = ECC_L_TABLE[version];
  const totalCodewords = Math.floor(numRawDataModules(version) / 8);
  return totalCodewords - eccPerBlock * numBlocks;
}

function appendBits(buf: number[], val: number, bitLen: number): void {
  for (let i = bitLen - 1; i >= 0; i--) {
    buf.push((val >>> i) & 1);
  }
}

function drawFunctionPatterns(version: number): {
  modules: boolean[][];
  isFunc: boolean[][];
} {
  const size = version * 4 + 17;
  const modules: boolean[][] = Array.from({ length: size }, () =>
    Array<boolean>(size).fill(false),
  );
  const isFunc: boolean[][] = Array.from({ length: size }, () =>
    Array<boolean>(size).fill(false),
  );

  const setFunc = (r: number, c: number, dark: boolean) => {
    if (r >= 0 && r < size && c >= 0 && c < size) {
      modules[r][c] = dark;
      isFunc[r][c] = true;
    }
  };

  // Timing patterns
  for (let i = 0; i < size; i++) {
    setFunc(6, i, i % 2 === 0);
    setFunc(i, 6, i % 2 === 0);
  }

  // Three finder patterns + white separators
  const drawFinder = (cr: number, cc: number) => {
    for (let dy = -4; dy <= 4; dy++) {
      for (let dx = -4; dx <= 4; dx++) {
        const dist = Math.max(Math.abs(dx), Math.abs(dy));
        const r = cr + dy;
        const c = cc + dx;
        if (r >= 0 && r < size && c >= 0 && c < size) {
          setFunc(r, c, dist !== 2 && dist !== 4);
        }
      }
    }
  };
  drawFinder(3, 3);
  drawFinder(3, size - 4);
  drawFinder(size - 4, 3);

  // Alignment patterns
  const alignCoords = alignmentPatternPositions(version);
  const lastIdx = alignCoords.length - 1;
  for (let i = 0; i < alignCoords.length; i++) {
    for (let j = 0; j < alignCoords.length; j++) {
      if (
        (i === 0 && j === 0) ||
        (i === 0 && j === lastIdx) ||
        (i === lastIdx && j === 0)
      ) {
        continue;
      }
      const cr = alignCoords[i];
      const cc = alignCoords[j];
      for (let dy = -2; dy <= 2; dy++) {
        for (let dx = -2; dx <= 2; dx++) {
          setFunc(cr + dy, cc + dx, Math.max(Math.abs(dx), Math.abs(dy)) !== 1);
        }
      }
    }
  }

  // Reserve format info bits (written after mask selection)
  for (let i = 0; i <= 5; i++) setFunc(8, i, false);
  setFunc(8, 7, false);
  setFunc(8, 8, false);
  setFunc(7, 8, false);
  for (let i = 9; i < 15; i++) setFunc(14 - i, 8, false);
  for (let i = 0; i < 8; i++) setFunc(8, size - 1 - i, false);
  for (let i = 8; i < 15; i++) setFunc(size - 15 + i, 8, false);
  setFunc(size - 8, 8, true); // Dark module

  // Version info (versions 7..20)
  if (version >= 7) {
    let rem = version;
    for (let i = 0; i < 12; i++) {
      rem = (rem << 1) ^ ((rem >>> 11) * 0x1f25);
    }
    const bits = (version << 12) | rem;
    for (let i = 0; i < 18; i++) {
      const dark = ((bits >>> i) & 1) !== 0;
      const a = size - 11 + (i % 3);
      const b = Math.floor(i / 3);
      setFunc(a, b, dark);
      setFunc(b, a, dark);
    }
  }

  return { modules, isFunc };
}

function drawFormatBits(modules: boolean[][], mask: number): void {
  const size = modules.length;
  // ECC Level L format indicator is 01
  const data = (0b01 << 3) | mask;
  let rem = data;
  for (let i = 0; i < 10; i++) {
    rem = (rem << 1) ^ ((rem >>> 9) * 0x537);
  }
  const bits = ((data << 10) | rem) ^ 0x5412;

  for (let i = 0; i <= 5; i++) modules[8][i] = ((bits >>> i) & 1) !== 0;
  modules[8][7] = ((bits >>> 6) & 1) !== 0;
  modules[8][8] = ((bits >>> 7) & 1) !== 0;
  modules[7][8] = ((bits >>> 8) & 1) !== 0;
  for (let i = 9; i < 15; i++) modules[14 - i][8] = ((bits >>> i) & 1) !== 0;

  for (let i = 0; i < 8; i++) modules[8][size - 1 - i] = ((bits >>> i) & 1) !== 0;
  for (let i = 8; i < 15; i++) modules[size - 15 + i][8] = ((bits >>> i) & 1) !== 0;
  modules[size - 8][8] = true;
}

function maskBit(mask: number, r: number, c: number): boolean {
  switch (mask) {
    case 0:
      return (r + c) % 2 === 0;
    case 1:
      return r % 2 === 0;
    case 2:
      return c % 3 === 0;
    case 3:
      return (r + c) % 3 === 0;
    case 4:
      return (Math.floor(r / 2) + Math.floor(c / 3)) % 2 === 0;
    case 5:
      return ((r * c) % 2) + ((r * c) % 3) === 0;
    case 6:
      return (((r * c) % 2) + ((r * c) % 3)) % 2 === 0;
    default:
      return (((r + c) % 2) + ((r * c) % 3)) % 2 === 0;
  }
}

function computePenalty(modules: boolean[][]): number {
  const size = modules.length;
  let penalty = 0;

  // Adjacent runs in rows and columns
  for (let r = 0; r < size; r++) {
    let runColor = modules[r][0];
    let runLen = 1;
    for (let c = 1; c < size; c++) {
      if (modules[r][c] === runColor) {
        runLen++;
        if (runLen === 5) penalty += 3;
        else if (runLen > 5) penalty += 1;
      } else {
        runColor = modules[r][c];
        runLen = 1;
      }
    }
  }
  for (let c = 0; c < size; c++) {
    let runColor = modules[0][c];
    let runLen = 1;
    for (let r = 1; r < size; r++) {
      if (modules[r][c] === runColor) {
        runLen++;
        if (runLen === 5) penalty += 3;
        else if (runLen > 5) penalty += 1;
      } else {
        runColor = modules[r][c];
        runLen = 1;
      }
    }
  }

  // 2x2 same-color blocks
  for (let r = 0; r < size - 1; r++) {
    for (let c = 0; c < size - 1; c++) {
      const b = modules[r][c];
      if (b === modules[r][c + 1] && b === modules[r + 1][c] && b === modules[r + 1][c + 1]) {
        penalty += 3;
      }
    }
  }

  // Balance of dark modules
  let dark = 0;
  for (let r = 0; r < size; r++) {
    for (let c = 0; c < size; c++) {
      if (modules[r][c]) dark++;
    }
  }
  const total = size * size;
  const k = Math.ceil(Math.abs(dark * 20 - total * 10) / total) - 1;
  penalty += Math.max(0, k) * 10;

  return penalty;
}

/**
 * Encodes a UTF-8 string into an ISO/IEC 18004 QR Code (ECC Level L, Versions 1..20).
 * Returns `null` if the string exceeds Version 20 capacity (~858 bytes).
 */
export function encodeQrCode(text: string): QrMatrix | null {
  const bytes = new TextEncoder().encode(text);

  // Find smallest version that fits Byte mode header (4 bits) + char count (8 or 16 bits) + data
  let version = -1;
  for (let v = 1; v < ECC_L_TABLE.length; v++) {
    const countBits = v <= 9 ? 8 : 16;
    const neededBits = 4 + countBits + bytes.length * 8;
    const capacityBits = dataCapacityBytesL(v) * 8;
    if (neededBits <= capacityBits) {
      version = v;
      break;
    }
  }
  if (version < 0) return null;

  const [eccPerBlock, numBlocks] = ECC_L_TABLE[version];
  const totalCodewords = Math.floor(numRawDataModules(version) / 8);
  const dataCapBytes = totalCodewords - eccPerBlock * numBlocks;
  const dataCapBits = dataCapBytes * 8;

  // Build data bitstream (Byte mode = 0100)
  const bits: number[] = [];
  appendBits(bits, 0b0100, 4);
  appendBits(bits, bytes.length, version <= 9 ? 8 : 16);
  for (let i = 0; i < bytes.length; i++) {
    appendBits(bits, bytes[i], 8);
  }
  // Terminator (up to 4 zero bits)
  appendBits(bits, 0, Math.min(4, dataCapBits - bits.length));
  // Pad to byte boundary
  while (bits.length % 8 !== 0) bits.push(0);
  // Pad alternating bytes 0xEC, 0x11
  let padToggle = true;
  while (bits.length < dataCapBits) {
    appendBits(bits, padToggle ? 0xec : 0x11, 8);
    padToggle = !padToggle;
  }

  const dataBytes = new Uint8Array(dataCapBytes);
  for (let i = 0; i < dataCapBytes; i++) {
    let val = 0;
    for (let b = 0; b < 8; b++) {
      val = (val << 1) | bits[i * 8 + b];
    }
    dataBytes[i] = val;
  }

  // Split into RS blocks & interleave
  const numShortBlocks = numBlocks - (totalCodewords % numBlocks);
  const shortBlockTotal = Math.floor(totalCodewords / numBlocks);
  const shortBlockDataLen = shortBlockTotal - eccPerBlock;
  const rsDiv = rsGeneratorPoly(eccPerBlock);

  const dataBlocks: Uint8Array[] = [];
  const eccBlocks: Uint8Array[] = [];
  let offset = 0;
  for (let b = 0; b < numBlocks; b++) {
    const len = shortBlockDataLen + (b < numShortBlocks ? 0 : 1);
    const slice = dataBytes.subarray(offset, offset + len);
    offset += len;
    dataBlocks.push(slice);
    eccBlocks.push(rsComputeRemainder(slice, rsDiv));
  }

  const interleaved: number[] = [];
  const maxDataLen = shortBlockDataLen + (numShortBlocks < numBlocks ? 1 : 0);
  for (let i = 0; i < maxDataLen; i++) {
    for (let b = 0; b < numBlocks; b++) {
      if (i < dataBlocks[b].length) interleaved.push(dataBlocks[b][i]);
    }
  }
  for (let i = 0; i < eccPerBlock; i++) {
    for (let b = 0; b < numBlocks; b++) {
      interleaved.push(eccBlocks[b][i]);
    }
  }

  // Place modules on grid (zigzag from bottom-right)
  const { modules: baseModules, isFunc } = drawFunctionPatterns(version);
  const size = baseModules.length;

  let bitIdx = 0;
  for (let right = size - 1; right >= 1; right -= 2) {
    if (right === 6) right = 5;
    const upward = ((right + 1) & 2) === 0;
    for (let vert = 0; vert < size; vert++) {
      const r = upward ? size - 1 - vert : vert;
      for (let j = 0; j < 2; j++) {
        const c = right - j;
        if (!isFunc[r][c]) {
          const byteIdx = bitIdx >>> 3;
          const dark =
            byteIdx < interleaved.length &&
            ((interleaved[byteIdx] >>> (7 - (bitIdx & 7))) & 1) !== 0;
          baseModules[r][c] = dark;
          bitIdx++;
        }
      }
    }
  }

  // Evaluate all 8 masks and pick the lowest penalty
  let bestModules = baseModules;
  let bestPenalty = Number.POSITIVE_INFINITY;
  for (let m = 0; m < 8; m++) {
    const candidate = baseModules.map((row, r) =>
      row.map((val, c) => (!isFunc[r][c] && maskBit(m, r, c) ? !val : val)),
    );
    drawFormatBits(candidate, m);
    const p = computePenalty(candidate);
    if (p < bestPenalty) {
      bestPenalty = p;
      bestModules = candidate;
    }
  }

  return { version, size, modules: bestModules };
}

/**
 * Converts a `QrMatrix` into a single compact SVG `<path>` `d` attribute string
 * (with 4-module quiet zone around the QR grid).
 */
export function qrMatrixToSvgPath(qr: QrMatrix, quietZone = 4): {
  viewBox: string;
  pathD: string;
} {
  const total = qr.size + quietZone * 2;
  const parts: string[] = [];
  for (let r = 0; r < qr.size; r++) {
    for (let c = 0; c < qr.size; c++) {
      if (qr.modules[r][c]) {
        parts.push(`M${c + quietZone},${r + quietZone}h1v1h-1z`);
      }
    }
  }
  return {
    viewBox: `0 0 ${total} ${total}`,
    pathD: parts.join(''),
  };
}
