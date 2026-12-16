// SPDX-License-Identifier: MIT OR Apache-2.0
// Pure-JS, QML-safe RFC 8878 Zstandard decompressor for ChunkTech v2 files.
// Runs natively in Qt 6 QML's V4 engine and Node.js:
//   - No BigInt, no optional chaining, no nullish coalescing, no TextDecoder, no Buffer
//   - No Java reserved words as identifiers
//   - Enforces a caller-supplied maximum decompressed size cap (zip-bomb guard)

var ZSTD_MAGIC_0 = 0x28
var ZSTD_MAGIC_1 = 0xb5
var ZSTD_MAGIC_2 = 0x2f
var ZSTD_MAGIC_3 = 0xfd

var MAX_BLOCK_SIZE = 131072
export var MAX_WINDOW_SIZE = 8388608
export var MAX_OUTPUT_SIZE = 4194304

// RFC 8878 §3.1.1.3.2.2 predefined FSE distributions
var PREDEF_LL_NORM = [
    4, 3, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 1, 1, 1,
    2, 2, 2, 2, 2, 2, 2, 2, 2, 3, 2, 1, 1, 1, 1, 1,
    -1, -1, -1, -1
]
var PREDEF_LL_LOG = 6

var PREDEF_ML_NORM = [
    1, 4, 3, 2, 2, 2, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, -1, -1,
    -1, -1, -1, -1, -1
]
var PREDEF_ML_LOG = 6

var PREDEF_OF_NORM = [
    1, 1, 1, 1, 1, 1, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, -1, -1, -1, -1, -1
]
var PREDEF_OF_LOG = 5

// RFC 8878 §3.1.1.3.2.1 Literals_Length & Match_Length code tables
var LL_BASE = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
    16, 18, 20, 22, 24, 28, 32, 40, 48, 64, 128, 256, 512, 1024, 2048, 4096,
    8192, 16384, 32768, 65536
]
var LL_BITS = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    1, 1, 1, 1, 2, 2, 3, 3, 4, 6, 7, 8, 9, 10, 11, 12,
    13, 14, 15, 16
]

var ML_BASE = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18,
    19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34,
    35, 37, 39, 41, 43, 47, 51, 59, 67, 83, 99, 131, 259, 515, 1027, 2051,
    4099, 8195, 16387, 32771, 65539
]
var ML_BITS = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    1, 1, 1, 1, 2, 2, 3, 3, 4, 4, 5, 7, 8, 9, 10, 11,
    12, 13, 14, 15, 16
]

function highBit(v) {
    var b = 0
    var x = v >>> 0
    while (x > 1) {
        x = x >>> 1
        b++
    }
    return b
}

function pow2(n) {
    if (n < 31) return 1 << n
    return Math.pow(2, n)
}

function readU32le(buf, pos) {
    return ((buf[pos] & 255)
        | ((buf[pos + 1] & 255) << 8)
        | ((buf[pos + 2] & 255) << 16)
        | ((buf[pos + 3] & 255) << 24)) >>> 0
}

// ── Reverse bit stream reader (RFC 8878 §4.1.1 / §4.2.2) ─────────────────────────

function makeRevBitReader(src, start, end) {
    if (end <= start) throw new Error("zstd: empty bitstream")
    var lastByte = src[end - 1] & 255
    if (lastByte === 0) throw new Error("zstd: invalid bitstream sentinel byte")
    var sentinelBit = highBit(lastByte)
    var totalBits = (end - start - 1) * 8 + sentinelBit
    return {
        src: src,
        start: start,
        bitPos: totalBits
    }
}

/** Read `n` bits (0..31) from MSB-end of the reverse stream. Returns 0 for n === 0. */
function revReadBits(r, n) {
    if (n === 0) return 0
    if (n > 31) throw new Error("zstd: bit read too wide")
    var nextPos = r.bitPos - n
    if (nextPos < 0) {
        // Clamp and track negative bitPos so callers can detect overflow cleanly.
        r.bitPos = nextPos
        return 0
    }
    r.bitPos = nextPos
    var val = 0
    var rem = n
    var pos = nextPos + n
    while (rem > 0) {
        var idx = Math.floor((pos - 1) / 8)
        var bitInByte = (pos - 1) % 8
        var take = bitInByte + 1
        if (take > rem) take = rem
        var shift = bitInByte + 1 - take
        var mask = (1 << take) - 1
        var chunk = ((r.src[r.start + idx] & 255) >>> shift) & mask
        val = val * pow2(take) + chunk
        pos -= take
        rem -= take
    }
    return val
}

/** Strict read: refuses if fewer than `n` bits remain. */
function revReadBitsStrict(r, n) {
    if (n === 0) return 0
    if (r.bitPos < n) throw new Error("zstd: truncated bitstream")
    return revReadBits(r, n)
}

/** Peek up to `n` bits (zero-padded on the right if fewer than `n` remain, for Huffman). */
function revPeekBitsPadded(r, n) {
    if (n === 0) return 0
    var avail = r.bitPos
    if (avail <= 0) return 0
    var take = avail < n ? avail : n
    var saved = r.bitPos
    var bits = revReadBits(r, take)
    r.bitPos = saved
    if (take < n) return bits << (n - take)
    return bits
}

// ── FSE table reading & building (RFC 8878 §4.1.1) ───────────────────────────────

function buildFseTable(norm, tableLog) {
    var tableSize = 1 << tableLog
    var tableMask = tableSize - 1
    var step = (tableSize >>> 1) + (tableSize >>> 3) + 3
    var sym = new Array(tableSize)
    var bits = new Array(tableSize)
    var base = new Array(tableSize)
    var symbolNext = new Array(norm.length)
    var highThreshold = tableSize - 1

    for (var s = 0; s < norm.length; s++) {
        if (norm[s] === -1) {
            sym[highThreshold] = s
            highThreshold--
            symbolNext[s] = 1
        } else {
            symbolNext[s] = norm[s]
        }
    }

    var pos = 0
    for (var sc = 0; sc < norm.length; sc++) {
        var cnt = norm[sc]
        if (cnt <= 0) continue
        for (var j = 0; j < cnt; j++) {
            sym[pos] = sc
            pos = (pos + step) & tableMask
            while (pos > highThreshold) {
                pos = (pos + step) & tableMask
            }
        }
    }
    if (pos !== 0) throw new Error("zstd: corrupt FSE table distribution")

    for (var i = 0; i < tableSize; i++) {
        var symbol = sym[i]
        var nextState = symbolNext[symbol]
        symbolNext[symbol] = nextState + 1
        var nb = tableLog - highBit(nextState)
        bits[i] = nb
        base[i] = (nextState << nb) - tableSize
    }

    return { log: tableLog, sym: sym, bits: bits, base: base }
}

function buildRleFseTable(symbol) {
    return { log: 0, sym: [symbol], bits: [0], base: [0] }
}

/** Read an FSE normalized-count table header starting at `src[start..limit]`. */
function readFseTable(src, start, limit, maxSymbol, maxLog) {
    var bytePos = start
    var bitBuf = 0
    var bitCount = 0

    function refill() {
        while (bitCount <= 24 && bytePos < limit) {
            bitBuf = (bitBuf | ((src[bytePos] & 255) << bitCount)) >>> 0
            bytePos++
            bitCount += 8
        }
    }
    function consume(n) {
        bitBuf = bitBuf >>> n
        bitCount -= n
    }

    refill()
    if (bitCount < 4) throw new Error("zstd: truncated FSE header")
    var accuracyLog = (bitBuf & 15) + 5
    consume(4)
    if (accuracyLog > maxLog) throw new Error("zstd: FSE accuracy log exceeds limit")

    var remaining = (1 << accuracyLog) + 1
    var threshold = 1 << accuracyLog
    var nbBits = accuracyLog + 1
    var norm = []
    var prevZero = false

    while (remaining > 1 && norm.length <= maxSymbol) {
        refill()
        if (prevZero) {
            var repeats = 0
            while (true) {
                refill()
                if (bitCount < 2) throw new Error("zstd: truncated FSE zero repeat")
                var two = bitBuf & 3
                consume(2)
                repeats += two
                if (norm.length + repeats > maxSymbol + 1) throw new Error("zstd: too many FSE symbols")
                if (two < 3) break
            }
            for (var r = 0; r < repeats; r++) {
                norm.push(0)
            }
            prevZero = false
            if (norm.length > maxSymbol) break
            refill()
        }

        var maxVal = 2 * threshold - 1 - remaining
        var lowMask = threshold - 1
        var val = bitBuf & lowMask
        if (val < maxVal) {
            if (bitCount < nbBits - 1) throw new Error("zstd: truncated FSE count")
            consume(nbBits - 1)
        } else {
            if (bitCount < nbBits) throw new Error("zstd: truncated FSE count")
            val = bitBuf & (2 * threshold - 1)
            if (val >= threshold) val -= maxVal
            consume(nbBits)
        }

        var count = val - 1
        if (count === -1) {
            remaining -= 1
        } else {
            remaining -= count
        }
        if (remaining < 1) throw new Error("zstd: FSE probability sum overflow")
        norm.push(count)
        prevZero = (count === 0)

        while (remaining < threshold) {
            nbBits--
            threshold = threshold >>> 1
        }
    }

    if (remaining !== 1) throw new Error("zstd: FSE probability table incomplete")
    var bytesRead = (bytePos - start) - Math.floor(bitCount / 8)
    var table = buildFseTable(norm, accuracyLog)
    return { table: table, bytesRead: bytesRead }
}

var PREDEF_LL_TABLE = buildFseTable(PREDEF_LL_NORM, PREDEF_LL_LOG)
var PREDEF_ML_TABLE = buildFseTable(PREDEF_ML_NORM, PREDEF_ML_LOG)
var PREDEF_OF_TABLE = buildFseTable(PREDEF_OF_NORM, PREDEF_OF_LOG)

// ── Huffman table reading & literal decoding (RFC 8878 §4.2) ─────────────────────

function buildHuffmanTable(weights) {
    var weightSum = 0
    var maxWeight = 0
    for (var i = 0; i < weights.length; i++) {
        var w = weights[i]
        if (w > 11) throw new Error("zstd: Huffman weight exceeds 11")
        if (w > 0) {
            weightSum += (1 << (w - 1))
            if (w > maxWeight) maxWeight = w
        }
    }
    if (weightSum === 0) throw new Error("zstd: empty Huffman weights")
    var maxBits = highBit(weightSum) + 1
    if (maxBits > 11) throw new Error("zstd: Huffman table log exceeds 11")
    var total = 1 << maxBits
    var leftover = total - weightSum
    if (leftover <= 0 || (leftover & (leftover - 1)) !== 0) {
        throw new Error("zstd: invalid Huffman weight sum")
    }
    var lastWeight = highBit(leftover) + 1
    var allWeights = weights.slice()
    allWeights.push(lastWeight)
    if (allWeights.length > 256) throw new Error("zstd: too many Huffman symbols")

    // Count symbols per weight (1..maxBits)
    var rankCount = new Array(13)
    for (var r = 0; r < 13; r++) rankCount[r] = 0
    for (var s = 0; s < allWeights.length; s++) {
        if (allWeights[s] > 0) rankCount[allWeights[s]]++
    }

    // Starting table index for each weight rank (lowest weight = longest code = smallest indices)
    var rankIdx = new Array(13)
    var idx = 0
    for (var wt = 1; wt <= maxBits; wt++) {
        rankIdx[wt] = idx
        idx += rankCount[wt] * (1 << (wt - 1))
    }
    if (idx !== total) throw new Error("zstd: Huffman table incomplete")

    var sym = new Array(total)
    var bits = new Array(total)
    for (var symId = 0; symId < allWeights.length; symId++) {
        var sw = allWeights[symId]
        if (sw === 0) continue
        var nb = maxBits + 1 - sw
        var span = 1 << (sw - 1)
        var startIdx = rankIdx[sw]
        rankIdx[sw] = startIdx + span
        for (var k = 0; k < span; k++) {
            sym[startIdx + k] = symId
            bits[startIdx + k] = nb
        }
    }

    return { maxBits: maxBits, sym: sym, bits: bits }
}

function readHuffmanTree(src, start, limit) {
    if (start >= limit) throw new Error("zstd: truncated Huffman header")
    var header = src[start] & 255
    var pos = start + 1
    var weights = []

    if (header >= 128) {
        var numWeights = header - 127
        var bytesNeeded = Math.floor((numWeights + 1) / 2)
        if (pos + bytesNeeded > limit) throw new Error("zstd: truncated direct Huffman weights")
        for (var i = 0; i < numWeights; i++) {
            var b = src[pos + Math.floor(i / 2)] & 255
            weights.push((i & 1) === 0 ? (b >>> 4) : (b & 15))
        }
        pos += bytesNeeded
    } else {
        var compSize = header
        if (pos + compSize > limit) throw new Error("zstd: truncated FSE Huffman weights")
        var fseRes = readFseTable(src, pos, pos + compSize, 12, 6)
        var fse = fseRes.table
        var streamStart = pos + fseRes.bytesRead
        var streamEnd = pos + compSize
        var br = makeRevBitReader(src, streamStart, streamEnd)
        var state1 = revReadBitsStrict(br, fse.log)
        var state2 = revReadBitsStrict(br, fse.log)
        while (true) {
            if (weights.length >= 255) throw new Error("zstd: too many FSE Huffman weights")
            weights.push(fse.sym[state1])
            var n1 = fse.bits[state1]
            if (br.bitPos < n1) {
                weights.push(fse.sym[state2])
                break
            }
            state1 = fse.base[state1] + revReadBits(br, n1)

            if (weights.length >= 255) throw new Error("zstd: too many FSE Huffman weights")
            weights.push(fse.sym[state2])
            var n2 = fse.bits[state2]
            if (br.bitPos < n2) {
                weights.push(fse.sym[state1])
                break
            }
            state2 = fse.base[state2] + revReadBits(br, n2)
        }
        pos += compSize
    }

    return { table: buildHuffmanTable(weights), nextPos: pos }
}

function decodeHuffmanStream(table, src, start, end, out, outOffset, expectedLen) {
    var br = makeRevBitReader(src, start, end)
    var maxBits = table.maxBits
    var sym = table.sym
    var bits = table.bits
    for (var i = 0; i < expectedLen; i++) {
        var peek = revPeekBitsPadded(br, maxBits)
        var nb = bits[peek]
        if (br.bitPos < nb) throw new Error("zstd: truncated Huffman stream")
        out[outOffset + i] = sym[peek]
        br.bitPos -= nb
    }
    if (br.bitPos !== 0) throw new Error("zstd: trailing bits in Huffman stream")
}

// ── Compressed block decoder ─────────────────────────────────────────────────────

function decodeLiterals(src, start, end, state) {
    if (start >= end) throw new Error("zstd: truncated literals header")
    var h0 = src[start] & 255
    var litType = h0 & 3
    var sizeFmt = (h0 >>> 2) & 3
    var pos = start
    var regenSize = 0
    var compSize = 0
    var numStreams = 1

    if (litType === 0 || litType === 1) {
        if (sizeFmt === 0 || sizeFmt === 2) {
            regenSize = h0 >>> 3
            pos += 1
        } else if (sizeFmt === 1) {
            if (pos + 2 > end) throw new Error("zstd: truncated literals size")
            regenSize = (h0 >>> 4) + ((src[pos + 1] & 255) << 4)
            pos += 2
        } else {
            if (pos + 3 > end) throw new Error("zstd: truncated literals size")
            regenSize = (h0 >>> 4) + ((src[pos + 1] & 255) << 4) + ((src[pos + 2] & 255) << 12)
            pos += 3
        }
        if (regenSize > MAX_BLOCK_SIZE) throw new Error("zstd: literals exceed block size")
        if (litType === 0) {
            if (pos + regenSize > end) throw new Error("zstd: truncated raw literals")
            var raw = new Array(regenSize)
            for (var r = 0; r < regenSize; r++) raw[r] = src[pos + r] & 255
            return { literals: raw, nextPos: pos + regenSize }
        } else {
            if (pos + 1 > end) throw new Error("zstd: truncated RLE literal")
            var val = src[pos] & 255
            var rle = new Array(regenSize)
            for (var k = 0; k < regenSize; k++) rle[k] = val
            return { literals: rle, nextPos: pos + 1 }
        }
    }

    // Compressed (2) or Treeless (3) literals
    if (sizeFmt === 0 || sizeFmt === 1) {
        if (pos + 3 > end) throw new Error("zstd: truncated compressed literals header")
        var h3 = (src[pos] & 255) | ((src[pos + 1] & 255) << 8) | ((src[pos + 2] & 255) << 16)
        regenSize = (h3 >>> 4) & 0x3ff
        compSize = (h3 >>> 14) & 0x3ff
        numStreams = sizeFmt === 0 ? 1 : 4
        pos += 3
    } else if (sizeFmt === 2) {
        if (pos + 4 > end) throw new Error("zstd: truncated compressed literals header")
        var h4 = readU32le(src, pos)
        regenSize = (h4 >>> 4) & 0x3fff
        compSize = (h4 >>> 18) & 0x3fff
        numStreams = 4
        pos += 4
    } else {
        if (pos + 5 > end) throw new Error("zstd: truncated compressed literals header")
        var b0 = src[pos] & 255
        var b1 = src[pos + 1] & 255
        var b2 = src[pos + 2] & 255
        var b3 = src[pos + 3] & 255
        var b4 = src[pos + 4] & 255
        regenSize = (b0 >>> 4) | (b1 << 4) | ((b2 & 0x3f) << 12)
        compSize = (b2 >>> 6) | (b3 << 2) | (b4 << 10)
        numStreams = 4
        pos += 5
    }

    if (regenSize > MAX_BLOCK_SIZE) throw new Error("zstd: literals exceed block size")
    if (pos + compSize > end) throw new Error("zstd: truncated compressed literals data")
    var dataEnd = pos + compSize

    var huff
    if (litType === 2) {
        var treeRes = readHuffmanTree(src, pos, dataEnd)
        huff = treeRes.table
        state.huff = huff
        pos = treeRes.nextPos
    } else {
        if (!state.huff) throw new Error("zstd: treeless literals without prior Huffman table")
        huff = state.huff
    }

    var out = new Array(regenSize)
    if (numStreams === 1) {
        decodeHuffmanStream(huff, src, pos, dataEnd, out, 0, regenSize)
    } else {
        if (pos + 6 > dataEnd) throw new Error("zstd: truncated Huffman jump table")
        var s1 = (src[pos] & 255) | ((src[pos + 1] & 255) << 8)
        var s2 = (src[pos + 2] & 255) | ((src[pos + 3] & 255) << 8)
        var s3 = (src[pos + 4] & 255) | ((src[pos + 5] & 255) << 8)
        pos += 6
        var totalStreamBytes = dataEnd - pos
        if (s1 + s2 + s3 > totalStreamBytes) throw new Error("zstd: invalid Huffman jump table")
        var s4 = totalStreamBytes - s1 - s2 - s3
        var chunkLen = Math.floor((regenSize + 3) / 4)
        var len4 = regenSize - 3 * chunkLen
        if (len4 < 0) throw new Error("zstd: invalid 4-stream literals length")
        decodeHuffmanStream(huff, src, pos, pos + s1, out, 0, chunkLen)
        decodeHuffmanStream(huff, src, pos + s1, pos + s1 + s2, out, chunkLen, chunkLen)
        decodeHuffmanStream(huff, src, pos + s1 + s2, pos + s1 + s2 + s3, out, 2 * chunkLen, chunkLen)
        decodeHuffmanStream(huff, src, pos + s1 + s2 + s3, pos + s1 + s2 + s3 + s4, out, 3 * chunkLen, len4)
    }

    return { literals: out, nextPos: dataEnd }
}

function readSeqTable(mode, src, pos, end, predef, prev, maxSym, maxLog) {
    if (mode === 0) return { table: predef, nextPos: pos }
    if (mode === 1) {
        if (pos >= end) throw new Error("zstd: truncated RLE sequence symbol")
        var sym = src[pos] & 255
        if (sym > maxSym) throw new Error("zstd: RLE sequence symbol out of range")
        return { table: buildRleFseTable(sym), nextPos: pos + 1 }
    }
    if (mode === 2) {
        var res = readFseTable(src, pos, end, maxSym, maxLog)
        return { table: res.table, nextPos: pos + res.bytesRead }
    }
    if (!prev) throw new Error("zstd: repeat sequence table without prior table")
    return { table: prev, nextPos: pos }
}

function decodeCompressedBlock(src, start, end, state, out, maxSize, windowSize) {
    var litRes = decodeLiterals(src, start, end, state)
    var literals = litRes.literals
    var pos = litRes.nextPos

    if (pos >= end) throw new Error("zstd: truncated sequences header")
    var b0 = src[pos++] & 255
    var numSeq = 0
    if (b0 === 0) {
        numSeq = 0
    } else if (b0 < 128) {
        numSeq = b0
    } else if (b0 < 255) {
        if (pos >= end) throw new Error("zstd: truncated sequence count")
        numSeq = ((b0 - 128) << 8) + (src[pos++] & 255)
    } else {
        if (pos + 2 > end) throw new Error("zstd: truncated sequence count")
        numSeq = (src[pos] & 255) + ((src[pos + 1] & 255) << 8) + 0x7f00
        pos += 2
    }

    if (numSeq === 0) {
        if (out.length + literals.length > maxSize) {
            throw new Error("zstd: decompressed output exceeds size limit")
        }
        for (var c = 0; c < literals.length; c++) out.push(literals[c])
        return
    }

    if (pos >= end) throw new Error("zstd: truncated sequence modes")
    var modes = src[pos++] & 255
    if ((modes & 3) !== 0) throw new Error("zstd: reserved sequence mode bits set")

    var llMode = (modes >>> 6) & 3
    var ofMode = (modes >>> 4) & 3
    var mlMode = (modes >>> 2) & 3

    var llRes = readSeqTable(llMode, src, pos, end, PREDEF_LL_TABLE, state.llTable, 35, 9)
    state.llTable = llRes.table
    pos = llRes.nextPos

    var ofRes = readSeqTable(ofMode, src, pos, end, PREDEF_OF_TABLE, state.ofTable, 31, 8)
    state.ofTable = ofRes.table
    pos = ofRes.nextPos

    var mlRes = readSeqTable(mlMode, src, pos, end, PREDEF_ML_TABLE, state.mlTable, 52, 9)
    state.mlTable = mlRes.table
    pos = mlRes.nextPos

    var llTable = state.llTable
    var ofTable = state.ofTable
    var mlTable = state.mlTable

    var br = makeRevBitReader(src, pos, end)
    var llState = revReadBitsStrict(br, llTable.log)
    var ofState = revReadBitsStrict(br, ofTable.log)
    var mlState = revReadBitsStrict(br, mlTable.log)

    var litPos = 0
    var rep = state.rep

    for (var s = 0; s < numSeq; s++) {
        var llCode = llTable.sym[llState]
        var ofCode = ofTable.sym[ofState]
        var mlCode = mlTable.sym[mlState]
        if (llCode > 35 || mlCode > 52 || ofCode > 31) {
            throw new Error("zstd: sequence code out of range")
        }

        // RFC 8878 §3.1.1.3.2.1: read extra bits in order OF, ML, LL
        var offsetValue = pow2(ofCode) + revReadBitsStrict(br, ofCode)
        var matchLen = ML_BASE[mlCode] + revReadBitsStrict(br, ML_BITS[mlCode])
        var litLen = LL_BASE[llCode] + revReadBitsStrict(br, LL_BITS[llCode])

        // Update FSE states for all sequences except the last: order LL, ML, OF
        if (s + 1 < numSeq) {
            llState = llTable.base[llState] + revReadBitsStrict(br, llTable.bits[llState])
            mlState = mlTable.base[mlState] + revReadBitsStrict(br, mlTable.bits[mlState])
            ofState = ofTable.base[ofState] + revReadBitsStrict(br, ofTable.bits[ofState])
        }

        // Repeat offset resolution (RFC 8878 §3.1.1.5)
        var actualOffset
        if (offsetValue > 3) {
            actualOffset = offsetValue - 3
            rep[2] = rep[1]
            rep[1] = rep[0]
            rep[0] = actualOffset
        } else {
            var repIdx = offsetValue - 1
            if (litLen === 0) repIdx += 1
            if (repIdx === 0) {
                actualOffset = rep[0]
            } else if (repIdx === 3) {
                actualOffset = rep[0] - 1
                if (actualOffset <= 0) throw new Error("zstd: invalid repeat offset")
                rep[2] = rep[1]
                rep[1] = rep[0]
                rep[0] = actualOffset
            } else {
                actualOffset = rep[repIdx]
                if (repIdx === 2) rep[2] = rep[1]
                rep[1] = rep[0]
                rep[0] = actualOffset
            }
        }

        if (litPos + litLen > literals.length) {
            throw new Error("zstd: literal length exceeds literals buffer")
        }
        if (out.length + litLen + matchLen > maxSize) {
            throw new Error("zstd: decompressed output exceeds size limit")
        }
        for (var li = 0; li < litLen; li++) {
            out.push(literals[litPos + li])
        }
        litPos += litLen

        if (actualOffset <= 0 || actualOffset > out.length || actualOffset > windowSize) {
            throw new Error("zstd: match offset out of range")
        }
        var matchStart = out.length - actualOffset
        for (var mi = 0; mi < matchLen; mi++) {
            out.push(out[matchStart + mi])
        }
    }

    if (br.bitPos !== 0) throw new Error("zstd: trailing bits in sequences stream")

    var remLit = literals.length - litPos
    if (out.length + remLit > maxSize) {
        throw new Error("zstd: decompressed output exceeds size limit")
    }
    for (var rl = 0; rl < remLit; rl++) {
        out.push(literals[litPos + rl])
    }
}

// ── Frame decoder ────────────────────────────────────────────────────────────────

/**
 * Decompress a Zstandard byte array (single or concatenated frames), refusing to
 * produce more than `maxSize` bytes (zip-bomb guard).
 */
export function zstdDecompress(bytes, maxSize) {
    if (!bytes || typeof bytes.length !== "number" || bytes.length < 4) {
        throw new Error("zstd: input is too short")
    }
    var cap = (typeof maxSize === "number" && isFinite(maxSize) && maxSize >= 0)
        ? Math.min(Math.floor(maxSize), MAX_OUTPUT_SIZE)
        : MAX_OUTPUT_SIZE
    var pos = 0
    var out = []

    while (pos < bytes.length) {
        if (pos + 4 > bytes.length) throw new Error("zstd: truncated frame magic")
        var m0 = bytes[pos] & 255
        var m1 = bytes[pos + 1] & 255
        var m2 = bytes[pos + 2] & 255
        var m3 = bytes[pos + 3] & 255

        // Skippable frame: 0x184D2A50..0x184D2A5F (LE: 50..5f 2a 4d 18)
        if ((m0 & 0xf0) === 0x50 && m1 === 0x2a && m2 === 0x4d && m3 === 0x18) {
            if (pos + 8 > bytes.length) throw new Error("zstd: truncated skippable frame")
            var skipLen = readU32le(bytes, pos + 4)
            pos += 8 + skipLen
            if (pos > bytes.length) throw new Error("zstd: skippable frame past end")
            continue
        }

        if (m0 !== ZSTD_MAGIC_0 || m1 !== ZSTD_MAGIC_1 || m2 !== ZSTD_MAGIC_2 || m3 !== ZSTD_MAGIC_3) {
            throw new Error("zstd: invalid frame magic")
        }
        pos += 4

        if (pos >= bytes.length) throw new Error("zstd: truncated frame header descriptor")
        var fhd = bytes[pos++] & 255
        if ((fhd & 0x08) !== 0) throw new Error("zstd: reserved frame header bit is set")
        var fcsFlag = (fhd >>> 6) & 3
        var singleSegment = (fhd & 0x20) !== 0
        var hasChecksum = (fhd & 0x04) !== 0
        var dictIdFlag = fhd & 3

        var windowSize = 0
        if (!singleSegment) {
            if (pos >= bytes.length) throw new Error("zstd: truncated window descriptor")
            var wd = bytes[pos++] & 255
            var exponent = wd >>> 3
            var mantissa = wd & 7
            var windowBase = pow2(10 + exponent)
            windowSize = windowBase + Math.floor(windowBase / 8) * mantissa
            if (windowSize > MAX_WINDOW_SIZE) {
                throw new Error("zstd: window size exceeds 8 MiB limit")
            }
        }

        var dictIdLen = dictIdFlag === 0 ? 0 : (dictIdFlag === 1 ? 1 : (dictIdFlag === 2 ? 2 : 4))
        if (pos + dictIdLen > bytes.length) throw new Error("zstd: truncated dictionary id")
        for (var di = 0; di < dictIdLen; di++) {
            if ((bytes[pos + di] & 255) !== 0) {
                throw new Error("zstd: dictionaries are not supported")
            }
        }
        pos += dictIdLen

        var frameContentSize = null
        if (fcsFlag === 0) {
            if (singleSegment) {
                if (pos >= bytes.length) throw new Error("zstd: truncated frame content size")
                frameContentSize = bytes[pos++] & 255
            }
        } else if (fcsFlag === 1) {
            if (pos + 2 > bytes.length) throw new Error("zstd: truncated frame content size")
            frameContentSize = ((bytes[pos] & 255) | ((bytes[pos + 1] & 255) << 8)) + 256
            pos += 2
        } else if (fcsFlag === 2) {
            if (pos + 4 > bytes.length) throw new Error("zstd: truncated frame content size")
            frameContentSize = readU32le(bytes, pos)
            pos += 4
        } else {
            if (pos + 8 > bytes.length) throw new Error("zstd: truncated frame content size")
            var fcsLo = readU32le(bytes, pos)
            var fcsHi = readU32le(bytes, pos + 4)
            if (fcsHi !== 0) throw new Error("zstd: frame content size exceeds 32-bit limit")
            frameContentSize = fcsLo
            pos += 8
        }

        if (frameContentSize !== null && out.length + frameContentSize > cap) {
            throw new Error("zstd: declared frame size exceeds size limit")
        }
        if (singleSegment) {
            windowSize = frameContentSize !== null ? frameContentSize : cap
            if (windowSize > MAX_WINDOW_SIZE) {
                throw new Error("zstd: window size exceeds 8 MiB limit")
            }
        }

        var frameStartOut = out.length
        var frameState = {
            huff: null,
            llTable: null,
            ofTable: null,
            mlTable: null,
            rep: [1, 4, 8]
        }

        var lastBlock = 0
        while (!lastBlock) {
            if (pos + 3 > bytes.length) throw new Error("zstd: truncated block header")
            var bh = (bytes[pos] & 255) | ((bytes[pos + 1] & 255) << 8) | ((bytes[pos + 2] & 255) << 16)
            pos += 3
            lastBlock = bh & 1
            var blockType = (bh >>> 1) & 3
            var blockSize = bh >>> 3

            if (blockType === 0) {
                if (blockSize > MAX_BLOCK_SIZE) throw new Error("zstd: raw block exceeds 128 KiB")
                if (pos + blockSize > bytes.length) throw new Error("zstd: truncated raw block")
                if (out.length + blockSize > cap) throw new Error("zstd: decompressed output exceeds size limit")
                for (var ri = 0; ri < blockSize; ri++) out.push(bytes[pos + ri] & 255)
                pos += blockSize
            } else if (blockType === 1) {
                if (blockSize > MAX_BLOCK_SIZE) throw new Error("zstd: RLE block exceeds 128 KiB")
                if (pos + 1 > bytes.length) throw new Error("zstd: truncated RLE block")
                if (out.length + blockSize > cap) throw new Error("zstd: decompressed output exceeds size limit")
                var fill = bytes[pos++] & 255
                for (var fi = 0; fi < blockSize; fi++) out.push(fill)
            } else if (blockType === 2) {
                if (blockSize > MAX_BLOCK_SIZE) throw new Error("zstd: compressed block exceeds 128 KiB")
                if (pos + blockSize > bytes.length) throw new Error("zstd: truncated compressed block")
                decodeCompressedBlock(bytes, pos, pos + blockSize, frameState, out, cap, windowSize)
                pos += blockSize
            } else {
                throw new Error("zstd: reserved block type")
            }
        }

        if (hasChecksum) {
            if (pos + 4 > bytes.length) throw new Error("zstd: truncated content checksum")
            pos += 4
        }

        if (frameContentSize !== null && (out.length - frameStartOut) !== frameContentSize) {
            throw new Error("zstd: decompressed frame size mismatch")
        }
    }

    return out
}
