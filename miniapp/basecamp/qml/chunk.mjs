// SPDX-License-Identifier: MIT OR Apache-2.0
// QML-safe ChunkTech reader and NFT collection art loader for LEZ v0.4.1.
// Ports lez_chunk_core (CIDv1, Borsh Instruction/Manifest v1+v2, Merkle verification) and
// lez-chunk's reader checks to plain JS for Qt 6 QML's V4 engine:
//   - No BigInt, no optional chaining, no nullish coalescing, no TextEncoder/TextDecoder
//   - No Buffer, no btoa/atob, no WebCrypto, no Java reserved words
//   - Reuses verify.mjs sha256, base58/base64, actorStateFromAccount and rpcCallXhr

import {
    sha256,
    hex,
    unhex,
    utf8,
    b58encode,
    b58decode32,
    b64decode,
    eq32,
    actorStateFromAccount,
    rpcCallXhr
} from "./verify.mjs"
import { DEPLOYED_TESTNET04 } from "./networks.mjs"
import { zstdDecompress } from "./zstd.mjs"

export var VERSION_1 = 1
export var VERSION_2 = 2
export var MAX_PIECE_V1 = 65536
export var MAX_PIECE = 458752
export var MAX_PIECES = 4096
export var MAX_FILENAME = 256
export var MAX_MIME = 128
export var ENCODING_NONE = 0
export var ENCODING_ZSTD = 1

export var APP_MAX_BYTES = 4194304
export var APP_MAX_PIECES = 64
export var ALLOWED_IMAGE_MIMES = ["image/png", "image/jpeg", "image/gif", "image/webp"]

export var CID_VERSION = 1
export var LEZ_CHUNK_CODEC = 0x300c01
export var SHA2_256_CODE = 0x12
export var CID_PREFIX = [0x01, 0x81, 0x98, 0xc0, 0x01, 0x12, 0x20]

export var LEAF_DOMAIN = utf8("lez-chunk/leaf/v1")
export var NODE_DOMAIN = utf8("lez-chunk/node/v1")

export var DEFAULT_CHUNK_PROGRAMS = DEPLOYED_TESTNET04.chunkPrograms.slice()

var B58 = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
var B64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"

var NFT_MAX_NAME_LEN = 64
var NFT_MAX_URI_LEN = 256
var NFT_MAX_CREATORS_LEN = 256

// ── Primitive helpers (QML-safe, no BigInt, no TextDecoder, no btoa) ─────────────

function u32leBytes(n) {
    var v = n >>> 0
    return [v & 255, (v >>> 8) & 255, (v >>> 16) & 255, (v >>> 24) & 255]
}

function readU32le(bytes, pos) {
    if (pos + 4 > bytes.length) throw new Error("unexpected end of data")
    return ((bytes[pos] & 255)
        | ((bytes[pos + 1] & 255) << 8)
        | ((bytes[pos + 2] & 255) << 16)
        | ((bytes[pos + 3] & 255) << 24)) >>> 0
}

/** Read a Borsh u64 size field as two u32 halves; refuse any non-zero high half. */
function readU64Size(bytes, pos, label) {
    if (pos + 8 > bytes.length) throw new Error("unexpected end of data reading " + label)
    var lo = readU32le(bytes, pos)
    var hi = readU32le(bytes, pos + 4)
    if (hi !== 0) throw new Error(label + " exceeds 32-bit size limit")
    return lo
}

function sliceArray(bytes, start, end) {
    var len = end - start
    var out = new Array(len)
    for (var i = 0; i < len; i++) out[i] = bytes[start + i] & 255
    return out
}

/** Strict UTF-8 decoder (rejects invalid sequences, overlong encodings and surrogates). */
export function decodeUtf8Strict(bytes, start, len) {
    var pos = start
    var end = start + len
    if (pos < 0 || end > bytes.length) throw new Error("UTF-8 slice out of bounds")
    var out = ""
    while (pos < end) {
        var b0 = bytes[pos++] & 255
        if (b0 < 0x80) {
            out += String.fromCharCode(b0)
        } else if (b0 >= 0xc2 && b0 <= 0xdf) {
            if (pos >= end) throw new Error("truncated UTF-8 sequence")
            var b1 = bytes[pos++] & 255
            if ((b1 & 0xc0) !== 0x80) throw new Error("invalid UTF-8 continuation byte")
            out += String.fromCharCode(((b0 & 0x1f) << 6) | (b1 & 0x3f))
        } else if (b0 >= 0xe0 && b0 <= 0xef) {
            if (pos + 1 >= end) throw new Error("truncated UTF-8 sequence")
            var c1 = bytes[pos++] & 255
            var c2 = bytes[pos++] & 255
            if ((c1 & 0xc0) !== 0x80 || (c2 & 0xc0) !== 0x80) throw new Error("invalid UTF-8 continuation byte")
            var cp3 = ((b0 & 0x0f) << 12) | ((c1 & 0x3f) << 6) | (c2 & 0x3f)
            if (cp3 < 0x800 || (cp3 >= 0xd800 && cp3 <= 0xdfff)) throw new Error("invalid UTF-8 code point")
            out += String.fromCharCode(cp3)
        } else if (b0 >= 0xf0 && b0 <= 0xf4) {
            if (pos + 2 >= end) throw new Error("truncated UTF-8 sequence")
            var d1 = bytes[pos++] & 255
            var d2 = bytes[pos++] & 255
            var d3 = bytes[pos++] & 255
            if ((d1 & 0xc0) !== 0x80 || (d2 & 0xc0) !== 0x80 || (d3 & 0xc0) !== 0x80) {
                throw new Error("invalid UTF-8 continuation byte")
            }
            var cp4 = ((b0 & 0x07) << 18) | ((d1 & 0x3f) << 12) | ((d2 & 0x3f) << 6) | (d3 & 0x3f)
            if (cp4 < 0x10000 || cp4 > 0x10ffff) throw new Error("invalid UTF-8 code point")
            var adj = cp4 - 0x10000
            out += String.fromCharCode(0xd800 + (adj >>> 10), 0xdc00 + (adj & 0x3ff))
        } else {
            throw new Error("invalid UTF-8 leading byte")
        }
    }
    return out
}

function hasControlChar(text) {
    for (var i = 0; i < text.length; i++) {
        var code = text.charCodeAt(i)
        if (code <= 0x1f || (code >= 0x7f && code <= 0x9f)) return true
    }
    return false
}

/** Pure-JS standard Base64 encoder (works in Qt QML V4 without btoa or Buffer). */
export function b64encode(bytes) {
    if (!bytes || bytes.length === 0) return ""
    var parts = []
    var i = 0
    var len = bytes.length
    while (i < len) {
        var b0 = bytes[i++] & 255
        var has1 = i < len
        var b1 = has1 ? (bytes[i++] & 255) : 0
        var has2 = i < len
        var b2 = has2 ? (bytes[i++] & 255) : 0
        var triple = (b0 << 16) | (b1 << 8) | b2
        parts.push(
            B64.charAt((triple >>> 18) & 63)
            + B64.charAt((triple >>> 12) & 63)
            + (has1 ? B64.charAt((triple >>> 6) & 63) : "=")
            + (has2 ? B64.charAt(triple & 63) : "=")
        )
    }
    return parts.join("")
}

// ── ChunkTech CIDv1 (multibase base58btc 'z', multicodec 0x300c01, sha2-256) ────

function base58Decode(text) {
    if (typeof text !== "string" || text.length === 0) {
        throw new Error("empty base58btc payload")
    }
    var zeros = 0
    while (zeros < text.length && text.charAt(zeros) === "1") zeros++
    var out = []
    for (var i = 0; i < text.length; i++) {
        var ch = text.charAt(i)
        var val = B58.indexOf(ch)
        if (val < 0) throw new Error("invalid base58btc character '" + ch + "'")
        var carry = val
        for (var j = 0; j < out.length; j++) {
            carry += out[j] * 58
            out[j] = carry & 255
            carry = Math.floor(carry / 256)
        }
        while (carry > 0) {
            out.push(carry & 255)
            carry = Math.floor(carry / 256)
        }
    }
    var res = new Array(zeros + out.length)
    for (var z = 0; z < zeros; z++) res[z] = 0
    for (var k = 0; k < out.length; k++) res[zeros + k] = out[out.length - 1 - k]
    return res
}

function uvarintDecode(bytes, offset) {
    var value = 0
    var shift = 0
    var pos = offset
    var mult = 1
    while (pos < bytes.length) {
        var b = bytes[pos++] & 255
        if (shift >= 49) throw new Error("uvarint overflow")
        if (shift > 0 && b === 0) throw new Error("non-minimal uvarint")
        value += (b & 0x7f) * mult
        if ((b & 0x80) === 0) return { value: value, nextPos: pos }
        shift += 7
        mult *= 128
    }
    throw new Error("truncated uvarint")
}

/**
 * Decode a ChunkTech CID (with or without `cid://` prefix) into its 64-char lowercase
 * hex manifest transaction hash. Throws a plain Error on any invalid input.
 */
export function decodeCid(cid) {
    if (typeof cid !== "string") throw new Error("expected a ChunkTech CID string")
    var trimmed = cid.trim()
    if (trimmed.slice(0, 6).toLowerCase() === "cid://") {
        trimmed = trimmed.slice(6).trim()
    }
    if (trimmed.length === 0 || trimmed.charAt(0) !== "z") {
        throw new Error("expected a base58btc CID starting with 'z'")
    }
    var raw = base58Decode(trimmed.slice(1))
    var v = uvarintDecode(raw, 0)
    if (v.value !== CID_VERSION) {
        throw new Error("expected CIDv1, got version " + v.value)
    }
    var c = uvarintDecode(raw, v.nextPos)
    if (c.value !== LEZ_CHUNK_CODEC) {
        throw new Error("expected lez-chunk multicodec 0x" + LEZ_CHUNK_CODEC.toString(16) + ", got 0x" + c.value.toString(16))
    }
    var h = uvarintDecode(raw, c.nextPos)
    if (h.value !== SHA2_256_CODE) {
        throw new Error("expected sha2-256 multihash (0x12), got 0x" + h.value.toString(16))
    }
    var l = uvarintDecode(raw, h.nextPos)
    if (l.value !== 32) {
        throw new Error("expected 32-byte sha2-256 digest, got " + l.value)
    }
    var rem = raw.length - l.nextPos
    if (rem !== 32) {
        throw new Error("expected 32 digest bytes in CID, got " + rem)
    }
    return hex(sliceArray(raw, l.nextPos, l.nextPos + 32))
}

/** Returns the 64-hex manifest hash if `cid` is a valid ChunkTech CID, otherwise null. */
export function tryDecodeCid(cid) {
    try {
        return decodeCid(cid)
    } catch (e) {
        return null
    }
}

/**
 * Encode a 32-byte manifest transaction hash (64-hex string or 32-byte array)
 * as a ChunkTech CIDv1 (`z...`).
 */
export function encodeCid(hashHexOrBytes) {
    var digest
    if (typeof hashHexOrBytes === "string") {
        digest = unhex(hashHexOrBytes)
    } else if (hashHexOrBytes && typeof hashHexOrBytes.length === "number") {
        digest = sliceArray(hashHexOrBytes, 0, hashHexOrBytes.length)
    } else {
        throw new Error("expected 64-hex string or 32-byte array")
    }
    if (digest.length !== 32) {
        throw new Error("expected 32 bytes for CID hash, got " + digest.length)
    }
    var raw = CID_PREFIX.concat(digest)
    return "z" + b58encode(raw)
}

// ── LEZ v0.4.1 PublicTransaction Borsh parser ────────────────────────────────────

/** Compute the LEZ public transaction hash: sha256(bytes[1..]). */
export function publicTxHash(bytes) {
    if (!bytes || typeof bytes.length !== "number" || bytes.length < 2) {
        throw new Error("transaction bytes are too short")
    }
    if ((bytes[0] & 255) !== 0) {
        throw new Error("transaction is not a public transaction")
    }
    return hex(sha256([sliceArray(bytes, 1, bytes.length)]))
}

/**
 * Parse a Borsh-encoded LEZ v0.4.1 `LeeTransaction::Public(PublicTransaction)` up to
 * `message.execution.root.to.program_account_id` and `message.execution.root.message`.
 * Returns `{ program, account, message }`.
 */
export function parsePublicTx(bytes) {
    if (!bytes || typeof bytes.length !== "number" || bytes.length < 1) {
        throw new Error("empty transaction")
    }
    if ((bytes[0] & 255) !== 0) {
        throw new Error("transaction is not a public transaction")
    }
    var pos = 1
    var len = bytes.length

    // PublicExecutionContext.actors: BTreeMap<Actor (64B), Authority (1B: 0=None, 1=Signer)>
    var actorCount = readU32le(bytes, pos)
    pos += 4
    if (actorCount > 4096 || pos + actorCount * 65 > len) {
        throw new Error("truncated public transaction actors")
    }
    for (var ai = 0; ai < actorCount; ai++) {
        var auth = bytes[pos + 64] & 255
        if (auth !== 0 && auth !== 1) {
            throw new Error("invalid actor authority tag " + auth)
        }
        pos += 65
    }

    // PublicExecutionContext.authorized_accounts: BTreeSet<AccountId (32B)>
    var authCount = readU32le(bytes, pos)
    pos += 4
    if (authCount > 4096 || pos + authCount * 32 > len) {
        throw new Error("truncated public transaction authorized accounts")
    }
    pos += authCount * 32

    // PublicExecutionContext.promotions: BTreeSet<u64 (8B)>
    var promoCount = readU32le(bytes, pos)
    pos += 4
    if (promoCount > 4096 || pos + promoCount * 8 > len) {
        throw new Error("truncated public transaction promotions")
    }
    pos += promoCount * 8

    // PublicExecutionContext.private_signers: BTreeSet<Actor (64B)>
    var privCount = readU32le(bytes, pos)
    pos += 4
    if (privCount > 4096 || pos + privCount * 64 > len) {
        throw new Error("truncated public transaction private signers")
    }
    pos += privCount * 64

    // PublicExecution.root: RootCall { to: Actor { account_id[32], program_account_id[32] }, message: Vec<u8> }
    if (pos + 64 > len) throw new Error("truncated public transaction root actor")
    var accountBytes = sliceArray(bytes, pos, pos + 32)
    var programBytes = sliceArray(bytes, pos + 32, pos + 64)
    pos += 64

    var msgLen = readU32le(bytes, pos)
    pos += 4
    if (pos + msgLen > len) throw new Error("truncated public transaction root message")
    var message = sliceArray(bytes, pos, pos + msgLen)

    return {
        account: b58encode(accountBytes),
        program: b58encode(programBytes),
        message: message
    }
}

// ── ChunkTech Instruction / Manifest Borsh parser & validation ──────────────────

export function validatePiece(index, total, data) {
    if (total === 0 || total > MAX_PIECES) {
        throw new Error("piece total must be in 1.." + MAX_PIECES + ", got " + total)
    }
    if (index >= total) {
        throw new Error("piece index " + index + " must be less than total " + total)
    }
    if (!data || data.length === 0) {
        throw new Error("piece data must not be empty")
    }
    if (data.length > MAX_PIECE) {
        throw new Error("piece data length " + data.length + " exceeds MAX_PIECE (" + MAX_PIECE + ")")
    }
}

export function validateManifest(m) {
    var maxPiece
    if (m.version === VERSION_1) {
        if (m.encoding !== ENCODING_NONE || m.originalSize !== m.totalSize) {
            throw new Error("a version 1 manifest has no encoding: encoding must be 0 and original_size == total_size")
        }
        maxPiece = MAX_PIECE_V1
    } else if (m.version === VERSION_2) {
        if (m.encoding === ENCODING_NONE) {
            if (m.originalSize !== m.totalSize) {
                throw new Error("encoding 0 stores the file as is: original_size (" + m.originalSize + ") must equal total_size (" + m.totalSize + ")")
            }
        } else if (m.encoding !== ENCODING_ZSTD) {
            throw new Error("unknown encoding " + m.encoding + " (0 = none, 1 = zstd)")
        }
        if (m.originalSize <= 0) {
            throw new Error("original_size must be > 0, got " + m.originalSize)
        }
        maxPiece = MAX_PIECE
    } else {
        throw new Error("unsupported manifest version " + m.version + ", expected 1 or 2")
    }

    if (m.totalSize <= 0) {
        throw new Error("empty file is refused (total_size must be > 0)")
    }
    if (m.pieceSize === 0 || m.pieceSize > maxPiece) {
        throw new Error("piece_size must be in 1.." + maxPiece + " for version " + m.version + ", got " + m.pieceSize)
    }
    if (m.total === 0 || m.total > MAX_PIECES) {
        throw new Error("total must be in 1.." + MAX_PIECES + ", got " + m.total)
    }
    var expectedTotal = Math.floor((m.totalSize + m.pieceSize - 1) / m.pieceSize)
    if (expectedTotal !== m.total) {
        throw new Error("total (" + m.total + ") does not match ceil(total_size " + m.totalSize + " / piece_size " + m.pieceSize + ") = " + expectedTotal)
    }
    if (!Array.isArray(m.pieceTxs) || m.pieceTxs.length !== m.total) {
        throw new Error("piece_txs length (" + (m.pieceTxs ? m.pieceTxs.length : 0) + ") must equal total (" + m.total + ")")
    }
    var fnByteLen = utf8(m.filename).length
    if (fnByteLen > MAX_FILENAME) {
        throw new Error("filename length " + fnByteLen + " exceeds MAX_FILENAME (" + MAX_FILENAME + ")")
    }
    if (hasControlChar(m.filename)) {
        throw new Error("filename must not contain control characters")
    }
    var mimeByteLen = utf8(m.mime).length
    if (mimeByteLen > MAX_MIME) {
        throw new Error("mime length " + mimeByteLen + " exceeds MAX_MIME (" + MAX_MIME + ")")
    }
    if (hasControlChar(m.mime)) {
        throw new Error("mime must not contain control characters")
    }
}

/**
 * Parse and validate a Borsh-encoded ChunkTech `Instruction` (Piece or Manifest v1/v2).
 * Refuses truncated input, trailing bytes, invalid UTF-8, or any rule violated in lez_chunk_core.
 */
export function parseInstruction(bytes) {
    if (!bytes || typeof bytes.length !== "number" || bytes.length < 1) {
        throw new Error("empty ChunkTech instruction")
    }
    var tag = bytes[0] & 255
    var pos = 1
    var len = bytes.length

    if (tag === 0) {
        if (pos + 44 > len) throw new Error("truncated Piece instruction")
        var root = sliceArray(bytes, pos, pos + 32)
        pos += 32
        var index = readU32le(bytes, pos)
        pos += 4
        var total = readU32le(bytes, pos)
        pos += 4
        var dataLen = readU32le(bytes, pos)
        pos += 4
        if (pos + dataLen !== len) {
            throw new Error("Piece data length mismatch: prefix declares " + dataLen + " bytes, message has " + (len - pos))
        }
        var data = sliceArray(bytes, pos, pos + dataLen)
        validatePiece(index, total, data)
        return {
            kind: "piece",
            root: root,
            rootHex: hex(root),
            index: index,
            total: total,
            data: data
        }
    }

    if (tag === 1) {
        if (pos + 1 + 32 + 8 + 4 + 4 + 32 > len) {
            throw new Error("truncated Manifest header")
        }
        var version = bytes[pos++] & 255
        var mRoot = sliceArray(bytes, pos, pos + 32)
        pos += 32
        var totalSize = readU64Size(bytes, pos, "total_size")
        pos += 8
        var pieceSize = readU32le(bytes, pos)
        pos += 4
        var mTotal = readU32le(bytes, pos)
        pos += 4
        var fileSha256 = sliceArray(bytes, pos, pos + 32)
        pos += 32

        var fnLen = readU32le(bytes, pos)
        pos += 4
        if (fnLen > MAX_FILENAME || pos + fnLen > len) {
            throw new Error("manifest filename length invalid or truncated")
        }
        var filename = decodeUtf8Strict(bytes, pos, fnLen)
        pos += fnLen

        var mimeLen = readU32le(bytes, pos)
        pos += 4
        if (mimeLen > MAX_MIME || pos + mimeLen > len) {
            throw new Error("manifest mime length invalid or truncated")
        }
        var mime = decodeUtf8Strict(bytes, pos, mimeLen)
        pos += mimeLen

        var pieceTxCount = readU32le(bytes, pos)
        pos += 4
        if (pieceTxCount > MAX_PIECES || pos + pieceTxCount * 32 > len) {
            throw new Error("manifest piece_txs length invalid or truncated")
        }
        var pieceTxs = new Array(pieceTxCount)
        var pieceTxsHex = new Array(pieceTxCount)
        for (var i = 0; i < pieceTxCount; i++) {
            var h = sliceArray(bytes, pos, pos + 32)
            pieceTxs[i] = h
            pieceTxsHex[i] = hex(h)
            pos += 32
        }

        var encoding = ENCODING_NONE
        var originalSize = totalSize
        if (version === VERSION_2) {
            if (pos + 1 + 8 > len) throw new Error("truncated version 2 manifest trailer")
            encoding = bytes[pos++] & 255
            originalSize = readU64Size(bytes, pos, "original_size")
            pos += 8
        }

        if (pos !== len) {
            throw new Error("manifest has " + (len - pos) + " trailing bytes")
        }

        var manifest = {
            kind: "manifest",
            version: version,
            root: mRoot,
            rootHex: hex(mRoot),
            totalSize: totalSize,
            pieceSize: pieceSize,
            total: mTotal,
            fileSha256: fileSha256,
            fileSha256Hex: hex(fileSha256),
            filename: filename,
            mime: mime,
            pieceTxs: pieceTxs,
            pieceTxsHex: pieceTxsHex,
            encoding: encoding,
            originalSize: originalSize
        }
        validateManifest(manifest)
        return manifest
    }

    throw new Error("unknown ChunkTech instruction tag " + tag)
}

// ── Merkle tree & full verification ──────────────────────────────────────────────

export function leafHash(index, data) {
    return sha256([LEAF_DOMAIN, u32leBytes(index), data])
}

export function nodeHash(left, right) {
    return sha256([NODE_DOMAIN, left, right])
}

export function merkleRootFromLeaves(leaves) {
    if (!leaves || leaves.length === 0) {
        throw new Error("cannot compute Merkle root of zero leaves")
    }
    var level = leaves.slice()
    while (level.length > 1) {
        var next = []
        var i = 0
        while (i + 1 < level.length) {
            next.push(nodeHash(level[i], level[i + 1]))
            i += 2
        }
        if (i < level.length) {
            next.push(level[i])
        }
        level = next
    }
    return level[0]
}

/**
 * Verify ordered decoded Piece objects against `manifest`, reassemble stored bytes,
 * decode encoding (raw or zstd, bounded by `manifest.originalSize` and `maxBytes`),
 * and check the whole-file SHA-256. Returns the verified original file bytes.
 */
export function verifyAndReassemble(manifest, pieces, maxBytes) {
    validateManifest(manifest)
    var cap = (typeof maxBytes === "number" && isFinite(maxBytes) && maxBytes > 0) ? maxBytes : APP_MAX_BYTES
    if (manifest.totalSize > cap || manifest.originalSize > cap) {
        throw new Error("file size exceeds the " + cap + "-byte limit")
    }
    if (!Array.isArray(pieces) || pieces.length !== manifest.total) {
        throw new Error("expected " + manifest.total + " pieces, got " + (pieces ? pieces.length : 0))
    }

    var p = manifest.pieceSize
    var lastIdx = manifest.total - 1
    var expectedLastLen = manifest.totalSize - lastIdx * p
    var leaves = new Array(manifest.total)
    var stored = new Array(manifest.totalSize)
    var outOff = 0

    for (var i = 0; i < manifest.total; i++) {
        var piece = pieces[i]
        if (!piece || piece.kind !== "piece") {
            throw new Error("piece " + i + " is not a Piece instruction")
        }
        if (!eq32(piece.root, manifest.root)) {
            throw new Error("piece " + i + " root mismatch")
        }
        if (piece.index !== i) {
            throw new Error("piece out of order at slot " + i + ": piece claims index " + piece.index)
        }
        if (piece.total !== manifest.total) {
            throw new Error("piece " + i + " claims total " + piece.total + ", manifest has " + manifest.total)
        }
        validatePiece(piece.index, piece.total, piece.data)
        var expectedLen = i === lastIdx ? expectedLastLen : p
        if (piece.data.length !== expectedLen) {
            throw new Error("piece " + i + " length is " + piece.data.length + ", expected " + expectedLen)
        }
        leaves[i] = leafHash(i, piece.data)
        for (var j = 0; j < piece.data.length; j++) {
            stored[outOff++] = piece.data[j] & 255
        }
    }

    var computedRoot = merkleRootFromLeaves(leaves)
    if (!eq32(computedRoot, manifest.root)) {
        throw new Error("Merkle root mismatch: computed " + hex(computedRoot) + ", manifest has " + manifest.rootHex)
    }
    if (outOff !== manifest.totalSize) {
        throw new Error("reassembled size " + outOff + " does not match manifest total_size " + manifest.totalSize)
    }

    var original
    if (manifest.encoding === ENCODING_NONE) {
        original = stored
    } else if (manifest.encoding === ENCODING_ZSTD) {
        var zstdCap = Math.min(manifest.originalSize, cap)
        original = zstdDecompress(stored, zstdCap)
    } else {
        throw new Error("unknown encoding " + manifest.encoding)
    }

    if (original.length !== manifest.originalSize) {
        throw new Error("decoded size " + original.length + " does not match manifest original_size " + manifest.originalSize)
    }

    var computedSha = sha256([original])
    if (!eq32(computedSha, manifest.fileSha256)) {
        throw new Error("file SHA-256 mismatch: computed " + hex(computedSha) + ", manifest has " + manifest.fileSha256Hex)
    }

    return original
}

// ── Reference NFT program State::Definition decoder (matches nft_wire.rs) ────────

/**
 * Decode an NFT program actor state buffer as `NftState::Definition`.
 * Returns `null` for an empty buffer; throws a plain Error if not a valid Definition.
 */
export function decodeNftDefinition(bytes) {
    if (!bytes || bytes.length === 0) return null
    var pos = 0
    var len = bytes.length
    var tag = bytes[pos++] & 255
    if (tag !== 0) {
        throw new Error("account state is not an NFT collection definition (tag " + tag + ")")
    }
    var nameLen = readU32le(bytes, pos)
    pos += 4
    if (nameLen > NFT_MAX_NAME_LEN || pos + nameLen > len) {
        throw new Error("NFT definition name is too long or truncated")
    }
    var name = decodeUtf8Strict(bytes, pos, nameLen)
    pos += nameLen

    // printable_supply: u128 little-endian (16 bytes)
    if (pos + 16 > len) throw new Error("truncated NFT definition printable_supply")
    var supplyBytes = sliceArray(bytes, pos, pos + 16)
    pos += 16

    if (pos >= len) throw new Error("truncated NFT definition metadata")
    var stdTag = bytes[pos++] & 255
    var standard
    if (stdTag === 0) standard = "Simple"
    else if (stdTag === 1) standard = "Expanded"
    else throw new Error("unknown NFT metadata standard " + stdTag)

    var uriLen = readU32le(bytes, pos)
    pos += 4
    if (uriLen > NFT_MAX_URI_LEN || pos + uriLen > len) {
        throw new Error("NFT metadata uri is too long or truncated")
    }
    var uri = decodeUtf8Strict(bytes, pos, uriLen)
    pos += uriLen

    var creatorsLen = readU32le(bytes, pos)
    pos += 4
    if (creatorsLen > NFT_MAX_CREATORS_LEN || pos + creatorsLen > len) {
        throw new Error("NFT metadata creators is too long or truncated")
    }
    var creators = decodeUtf8Strict(bytes, pos, creatorsLen)
    pos += creatorsLen

    if (pos !== len) {
        throw new Error("NFT definition has trailing bytes")
    }

    return {
        name: name,
        printableSupplyBytes: supplyBytes,
        metadata: {
            standard: standard,
            uri: uri,
            creators: creators
        }
    }
}

// ── Async RPC loaders (using verify.mjs rpcCallXhr) ──────────────────────────────

function errorMessage(e) {
    return String(e && e.message ? e.message : e)
}

function callRpc(rpcUrl, method, params, onDone, xhrOpts) {
    if (xhrOpts && typeof xhrOpts.rpcCall === "function") {
        xhrOpts.rpcCall(method, params, onDone)
        return
    }
    rpcCallXhr(rpcUrl, method, params, onDone, xhrOpts)
}

function fetchVerifiedTx(rpcUrl, expectedHashHex, onDone, xhrOpts) {
    callRpc(rpcUrl, "getTransaction", [expectedHashHex], function(err, result) {
        if (err) {
            onDone("Could not read transaction from LEZ (" + err + ").", null)
            return
        }
        if (result === null || result === undefined) {
            onDone("Transaction " + expectedHashHex.slice(0, 12) + "… is not on the chain.", null)
            return
        }
        if (!Array.isArray(result) || typeof result[0] !== "string") {
            onDone("Unexpected getTransaction reply from LEZ RPC.", null)
            return
        }
        var txBytes
        try {
            txBytes = b64decode(result[0])
        } catch (eB64) {
            onDone("Invalid base64 transaction from LEZ RPC: " + errorMessage(eB64), null)
            return
        }
        var actualHash
        try {
            actualHash = publicTxHash(txBytes)
        } catch (eHash) {
            onDone(errorMessage(eHash), null)
            return
        }
        if (actualHash !== expectedHashHex) {
            onDone("The RPC returned a different transaction than requested (" + expectedHashHex.slice(0, 12) + "…).", null)
            return
        }
        var parsed
        try {
            parsed = parsePublicTx(txBytes)
        } catch (eParse) {
            onDone("Could not read LEZ public transaction: " + errorMessage(eParse), null)
            return
        }
        onDone(null, {
            hash: actualHash,
            blockId: result.length > 1 ? result[1] : null,
            program: parsed.program,
            account: parsed.account,
            message: parsed.message
        })
    }, xhrOpts)
}

/**
 * Load, verify and assemble a ChunkTech image file directly from a LEZ JSON-RPC endpoint.
 *
 * Calls `onDone({ ok, cid, manifestHash, program, version, encoding, filename, mime, size,
 * storedSize, pieces, sha256, bytes, dataUrl, error })`.
 */
export function loadChunkFile(rpcUrl, cid, onDone, opts) {
    var o = opts || {}
    var url = typeof rpcUrl === "string" ? rpcUrl.trim() : ""
    var programs = Array.isArray(o.programs) ? o.programs : DEFAULT_CHUNK_PROGRAMS
    var maxBytes = (typeof o.maxBytes === "number" && isFinite(o.maxBytes) && o.maxBytes > 0) ? o.maxBytes : APP_MAX_BYTES
    var maxPieces = (typeof o.maxPieces === "number" && isFinite(o.maxPieces) && o.maxPieces > 0) ? o.maxPieces : APP_MAX_PIECES
    var allowedMimes = Array.isArray(o.allowedMimes) ? o.allowedMimes : ALLOWED_IMAGE_MIMES
    var xhrOpts = { createXhr: o.createXhr, timeoutMs: o.timeoutMs, rpcCall: o.rpcCall }

    function fail(msg, extra) {
        var ex = extra || {}
        onDone({
            ok: false,
            cid: ex.cid || "",
            manifestHash: ex.manifestHash || "",
            program: ex.program || "",
            version: ex.version || 0,
            encoding: ex.encoding || 0,
            filename: ex.filename || "",
            mime: "",
            size: 0,
            storedSize: 0,
            pieces: 0,
            sha256: "",
            bytes: null,
            dataUrl: "",
            error: msg
        })
    }

    if (!url && typeof o.rpcCall !== "function") {
        fail("No LEZ RPC URL is configured for this network.")
        return
    }

    var manifestHash
    var canonicalCid
    try {
        manifestHash = decodeCid(cid)
        canonicalCid = encodeCid(manifestHash)
    } catch (eCid) {
        fail("Invalid ChunkTech CID: " + errorMessage(eCid))
        return
    }

    fetchVerifiedTx(url, manifestHash, function(errM, mTx) {
        if (errM) {
            fail(errM, { cid: canonicalCid, manifestHash: manifestHash })
            return
        }
        var inst
        try {
            inst = parseInstruction(mTx.message)
        } catch (eInst) {
            fail("Manifest transaction does not carry a valid ChunkTech instruction: " + errorMessage(eInst), {
                cid: canonicalCid, manifestHash: manifestHash, program: mTx.program
            })
            return
        }
        if (inst.kind !== "manifest") {
            fail("This CID points to a piece transaction, not a ChunkTech manifest.", {
                cid: canonicalCid, manifestHash: manifestHash, program: mTx.program
            })
            return
        }
        if (programs.length > 0 && programs.indexOf(mTx.program) < 0) {
            fail("This manifest was sent to an unrecognized program (" + mTx.program + "), not a ChunkTech program on this network.", {
                cid: canonicalCid, manifestHash: manifestHash, program: mTx.program
            })
            return
        }
        if (allowedMimes.length > 0 && allowedMimes.indexOf(inst.mime) < 0) {
            fail("Unsupported art media type (" + (inst.mime || "none") + "); only PNG, JPEG, GIF and WebP images are shown.", {
                cid: canonicalCid, manifestHash: manifestHash, program: mTx.program,
                version: inst.version, encoding: inst.encoding, filename: inst.filename
            })
            return
        }
        if (inst.total > maxPieces) {
            fail("This art uses " + inst.total + " pieces, over this app's limit of " + maxPieces + " pieces.", {
                cid: canonicalCid, manifestHash: manifestHash, program: mTx.program,
                version: inst.version, encoding: inst.encoding, filename: inst.filename
            })
            return
        }
        if (inst.totalSize > maxBytes || inst.originalSize > maxBytes) {
            fail("This art is over this app's 4 MiB size limit.", {
                cid: canonicalCid, manifestHash: manifestHash, program: mTx.program,
                version: inst.version, encoding: inst.encoding, filename: inst.filename
            })
            return
        }

        var manifestProgram = mTx.program
        var pieces = new Array(inst.total)

        function fetchPiece(idx) {
            if (idx >= inst.total) {
                var fileBytes
                try {
                    fileBytes = verifyAndReassemble(inst, pieces, maxBytes)
                } catch (eVerify) {
                    fail("Art verification failed: " + errorMessage(eVerify), {
                        cid: canonicalCid, manifestHash: manifestHash, program: manifestProgram,
                        version: inst.version, encoding: inst.encoding, filename: inst.filename
                    })
                    return
                }
                var dataUrl = "data:" + inst.mime + ";base64," + b64encode(fileBytes)
                onDone({
                    ok: true,
                    cid: canonicalCid,
                    manifestHash: manifestHash,
                    program: manifestProgram,
                    version: inst.version,
                    encoding: inst.encoding,
                    filename: inst.filename,
                    mime: inst.mime,
                    size: fileBytes.length,
                    storedSize: inst.totalSize,
                    pieces: inst.total,
                    sha256: inst.fileSha256Hex,
                    bytes: fileBytes,
                    dataUrl: dataUrl,
                    error: null
                })
                return
            }

            var pieceHash = inst.pieceTxsHex[idx]
            fetchVerifiedTx(url, pieceHash, function(errP, pTx) {
                if (errP) {
                    fail("Piece " + idx + ": " + errP, {
                        cid: canonicalCid, manifestHash: manifestHash, program: manifestProgram,
                        version: inst.version, encoding: inst.encoding, filename: inst.filename
                    })
                    return
                }
                if (pTx.program !== manifestProgram) {
                    fail("Piece " + idx + " was sent to program " + pTx.program + ", not the manifest's program " + manifestProgram + ".", {
                        cid: canonicalCid, manifestHash: manifestHash, program: manifestProgram,
                        version: inst.version, encoding: inst.encoding, filename: inst.filename
                    })
                    return
                }
                var pInst
                try {
                    pInst = parseInstruction(pTx.message)
                } catch (ePInst) {
                    fail("Piece " + idx + " is not a valid ChunkTech instruction: " + errorMessage(ePInst), {
                        cid: canonicalCid, manifestHash: manifestHash, program: manifestProgram,
                        version: inst.version, encoding: inst.encoding, filename: inst.filename
                    })
                    return
                }
                if (pInst.kind !== "piece") {
                    fail("Piece " + idx + " transaction carries a Manifest instead of a Piece.", {
                        cid: canonicalCid, manifestHash: manifestHash, program: manifestProgram,
                        version: inst.version, encoding: inst.encoding, filename: inst.filename
                    })
                    return
                }
                pieces[idx] = pInst
                fetchPiece(idx + 1)
            }, xhrOpts)
        }

        fetchPiece(0)
    }, xhrOpts)
}

/**
 * Chain-first collection art loader:
 * 1. Read the collection's NFT Definition via `getAccountView`.
 * 2. If its `metadata.uri` is a valid ChunkTech CID (with or without `cid://`), load that.
 * 3. Otherwise fall back to the pinned `fallbackCid` (`networks.mjs` `artCid`).
 *
 * Calls `onDone` with the `loadChunkFile` result plus `source` ("chain" | "pinned"),
 * `sourceLabel`, `collectionName`, and `collectionUri`.
 */
export function loadCollectionArt(args, onDone) {
    var a = args || {}
    var rpcUrl = typeof a.rpcUrl === "string" ? a.rpcUrl.trim() : ""
    var nftProgram = typeof a.nftProgram === "string" ? a.nftProgram.trim() : ""
    var collection = typeof a.collection === "string" ? a.collection.trim() : ""
    var fallbackCid = typeof a.fallbackCid === "string" ? a.fallbackCid.trim() : ""
    var xhrOpts = { createXhr: a.createXhr, timeoutMs: a.timeoutMs, rpcCall: a.rpcCall }
    var loadOpts = {
        programs: a.programs,
        maxBytes: a.maxBytes,
        maxPieces: a.maxPieces,
        allowedMimes: a.allowedMimes,
        createXhr: a.createXhr,
        timeoutMs: a.timeoutMs,
        rpcCall: a.rpcCall
    }

    function loadWithSource(chosenCid, source, sourceLabel, colName, colUri) {
        if (!chosenCid) {
            onDone({
                ok: false,
                cid: "",
                manifestHash: "",
                program: "",
                version: 0,
                encoding: 0,
                filename: "",
                mime: "",
                size: 0,
                storedSize: 0,
                pieces: 0,
                sha256: "",
                bytes: null,
                dataUrl: "",
                source: source,
                sourceLabel: sourceLabel,
                collectionName: colName,
                collectionUri: colUri,
                error: "No ChunkTech art CID is available on chain or in networks.mjs for this collection."
            })
            return
        }
        loadChunkFile(rpcUrl, chosenCid, function(res) {
            res.source = source
            res.sourceLabel = sourceLabel
            res.collectionName = colName
            res.collectionUri = colUri
            onDone(res)
        }, loadOpts)
    }

    if (!rpcUrl && typeof a.rpcCall !== "function") {
        loadWithSource("", "none", "No RPC configured", "", "")
        return
    }

    var programBytes = null
    var colBytes = null
    try {
        if (nftProgram) programBytes = b58decode32(nftProgram)
        if (collection) colBytes = b58decode32(collection)
    } catch (eIds) {
        programBytes = null
        colBytes = null
    }

    if (!programBytes || !colBytes) {
        loadWithSource(fallbackCid, "pinned", "Pinned art CID (collection not set)", "", "")
        return
    }

    var params = [{ account_id: collection, program_account_id: nftProgram }]
    callRpc(rpcUrl, "getAccountView", params, function(err, account) {
        if (err) {
            loadWithSource(fallbackCid, "pinned", "Pinned art CID (could not read collection definition)", "", "")
            return
        }
        var state
        try {
            state = actorStateFromAccount(account, programBytes)
        } catch (eState) {
            loadWithSource(fallbackCid, "pinned", "Pinned art CID (collection state unreadable)", "", "")
            return
        }
        var def = null
        try {
            def = decodeNftDefinition(state)
        } catch (eDef) {
            loadWithSource(fallbackCid, "pinned", "Pinned art CID (collection definition unreadable)", "", "")
            return
        }
        if (!def) {
            loadWithSource(fallbackCid, "pinned", "Pinned art CID (no collection definition on chain)", "", "")
            return
        }
        var uri = def.metadata && typeof def.metadata.uri === "string" ? def.metadata.uri.trim() : ""
        if (uri !== "" && tryDecodeCid(uri) !== null) {
            loadWithSource(uri, "chain", "Collection definition URI on chain", def.name, uri)
            return
        }
        var reason = uri === ""
            ? "Pinned art CID (collection URI on chain is empty)"
            : "Pinned art CID (collection URI is not a ChunkTech CID)"
        loadWithSource(fallbackCid, "pinned", reason, def.name, uri)
    }, xhrOpts)
}
