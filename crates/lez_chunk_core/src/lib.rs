// SPDX-License-Identifier: MIT OR Apache-2.0
//! Core library for `lez-chunk` (ChunkTech for Logos LEZ v0.4.1).
//!
//! Vendored from `logos-names` (`lez_chunk_core/`) at commit `5edefd3`.
//!
//! Stores arbitrary non-empty files permanently in LEZ public transaction payloads rather than
//! in account state. All logic lives here so it can be tested on the host and shared between
//! the RISC Zero guest (`logos_lez_chunk`) and the `pioneers-cli` / `logos_pioneers_core` client.

use borsh::{BorshDeserialize, BorshSerialize};
use lee_core::program::{ReceiveInput, Response};

/// Manifest format version 1: raw pieces of at most [`MAX_PIECE_V1`] bytes (SPEC.md).
pub const VERSION_1: u8 = 1;

/// Manifest format version 2: adds `encoding` and `original_size`, pieces up to [`MAX_PIECE`].
pub const VERSION_2: u8 = 2;

/// Newest manifest format version.
pub const FORMAT_VERSION: u8 = VERSION_2;

/// Default piece payload size in bytes (64 KiB).
pub const DEFAULT_PIECE_SIZE: u32 = 65_536;

/// Largest piece a version 1 manifest may use (64 KiB).
pub const MAX_PIECE_V1: usize = 65_536;

/// Largest piece accepted on-chain and by a version 2 manifest (448 KiB).
pub const MAX_PIECE: usize = 458_752;

/// `encoding` value: the stored bytes are the file itself.
pub const ENCODING_NONE: u8 = 0;

/// `encoding` value: the stored bytes are one zstd stream of the whole file.
pub const ENCODING_ZSTD: u8 = 1;

/// zstd level the uploader uses (any level decodes the same; readers do not check it).
pub const ZSTD_LEVEL: i32 = 19;

/// Largest `original_size` a version 2 manifest may declare (4 GiB): bounds what a reader
/// decompresses.
pub const MAX_ORIGINAL_SIZE: u64 = 1 << 32;

/// Maximum number of pieces a single manifest may reference (4096 × 32 B = 128 KiB of hashes).
pub const MAX_PIECES: u32 = 4_096;

/// Maximum UTF-8 byte length of `Manifest::filename`.
pub const MAX_FILENAME: usize = 256;

/// Maximum UTF-8 byte length of `Manifest::mime`.
pub const MAX_MIME: usize = 128;

/// Domain separation prefix for Merkle leaf hashes (17 bytes, no NUL terminator).
pub const LEAF_DOMAIN: &[u8] = b"lez-chunk/leaf/v1";

/// Domain separation prefix for internal Merkle node hashes (17 bytes, no NUL terminator).
pub const NODE_DOMAIN: &[u8] = b"lez-chunk/node/v1";

/// Current LEZ storage gas floor (LEZ base units per transaction byte).
pub const STORAGE_FEE_FLOOR_PER_BYTE: u128 = 8;

/// CID version for `lez-chunk` manifest addresses (CIDv1).
pub const CID_VERSION: u64 = 1;

/// Multicodec for a `lez-chunk` manifest (private-use range `0x300000..=0x3fffff`).
pub const LEZ_CHUNK_CODEC: u64 = 0x300c01;

/// Multihash code for SHA2-256 (`0x12`).
pub const SHA2_256_CODE: u64 = 0x12;

/// Binary CIDv1 prefix before the 32-byte manifest transaction hash:
/// `uvarint(1) ‖ uvarint(0x300c01) ‖ uvarint(0x12) ‖ uvarint(32)`.
pub const CID_PREFIX: [u8; 7] = [0x01, 0x81, 0x98, 0xc0, 0x01, 0x12, 0x20];

/// On-chain instruction payload (Borsh-serialized as the root message of a LEZ public tx).
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum Instruction {
    /// One raw piece of a file. Sent for `index = 0..total`.
    Piece {
        /// Merkle root of the complete file.
        root: [u8; 32],
        /// Zero-based piece index (`0 <= index < total`).
        index: u32,
        /// Total number of pieces in the file (`1 <= total <= MAX_PIECES`).
        total: u32,
        /// Raw piece bytes (`1 <= data.len() <= MAX_PIECE`), no base64.
        data: Vec<u8>,
    },
    /// Final manifest transaction anchoring the file. Its transaction hash is the file's handle.
    Manifest(Manifest),
}

/// File manifest sent as the last transaction after all pieces are included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub version: u8,
    pub root: [u8; 32],
    pub total_size: u64,
    pub piece_size: u32,
    pub total: u32,
    pub file_sha256: [u8; 32],
    pub filename: String,
    pub mime: String,
    pub piece_txs: Vec<[u8; 32]>,
    pub encoding: u8,
    pub original_size: u64,
}

impl BorshSerialize for Manifest {
    fn serialize<W: borsh::io::Write>(&self, writer: &mut W) -> borsh::io::Result<()> {
        self.version.serialize(writer)?;
        self.root.serialize(writer)?;
        self.total_size.serialize(writer)?;
        self.piece_size.serialize(writer)?;
        self.total.serialize(writer)?;
        self.file_sha256.serialize(writer)?;
        self.filename.serialize(writer)?;
        self.mime.serialize(writer)?;
        self.piece_txs.serialize(writer)?;
        if self.version == VERSION_2 {
            self.encoding.serialize(writer)?;
            self.original_size.serialize(writer)?;
        }
        Ok(())
    }
}

impl BorshDeserialize for Manifest {
    fn deserialize_reader<R: borsh::io::Read>(reader: &mut R) -> borsh::io::Result<Self> {
        let version = u8::deserialize_reader(reader)?;
        let root = <[u8; 32]>::deserialize_reader(reader)?;
        let total_size = u64::deserialize_reader(reader)?;
        let piece_size = u32::deserialize_reader(reader)?;
        let total = u32::deserialize_reader(reader)?;
        let file_sha256 = <[u8; 32]>::deserialize_reader(reader)?;
        let filename = String::deserialize_reader(reader)?;
        let mime = String::deserialize_reader(reader)?;
        let piece_txs = Vec::<[u8; 32]>::deserialize_reader(reader)?;
        let (encoding, original_size) = if version == VERSION_2 {
            (
                u8::deserialize_reader(reader)?,
                u64::deserialize_reader(reader)?,
            )
        } else {
            (ENCODING_NONE, total_size)
        };
        Ok(Self {
            version,
            root,
            total_size,
            piece_size,
            total,
            file_sha256,
            filename,
            mime,
            piece_txs,
            encoding,
            original_size,
        })
    }
}

/// Decoded `Instruction::Piece` fields used during retrieval and verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PieceData {
    pub root: [u8; 32],
    pub index: u32,
    pub total: u32,
    pub data: Vec<u8>,
}

impl PieceData {
    pub fn from_instruction(instruction: Instruction) -> Result<Self, String> {
        match instruction {
            Instruction::Piece {
                root,
                index,
                total,
                data,
            } => Ok(Self {
                root,
                index,
                total,
                data,
            }),
            Instruction::Manifest(_) => Err("expected a Piece instruction, got a Manifest".into()),
        }
    }
}

/// Deterministic chunking and Merkle computation output for a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkBundle {
    pub root: [u8; 32],
    pub file_sha256: [u8; 32],
    pub total_size: u64,
    pub piece_size: u32,
    pub total: u32,
    pub pieces: Vec<Vec<u8>>,
    pub leaves: Vec<[u8; 32]>,
}

// --- hashing & Merkle tree ------------------------------------------------------------------

/// Computes SHA-256 using the RISC Zero SHA-256 implementation (identical on host and guest).
#[must_use]
pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    use risc0_zkvm::sha::{Impl, Sha256 as _};
    let digest = Impl::hash_bytes(bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(digest.as_bytes());
    out
}

/// Computes `SHA-256("lez-chunk/leaf/v1" ‖ u32le(index) ‖ data)`.
#[must_use]
pub fn leaf_hash(index: u32, data: &[u8]) -> [u8; 32] {
    let mut buf = Vec::with_capacity(LEAF_DOMAIN.len() + 4 + data.len());
    buf.extend_from_slice(LEAF_DOMAIN);
    buf.extend_from_slice(&index.to_le_bytes());
    buf.extend_from_slice(data);
    sha256(&buf)
}

/// Computes `SHA-256("lez-chunk/node/v1" ‖ left ‖ right)`.
#[must_use]
pub fn node_hash(left: &[u8; 32], right: &[u8; 32]) -> [u8; 32] {
    let mut buf = [0u8; 17 + 64];
    buf[..17].copy_from_slice(NODE_DOMAIN);
    buf[17..49].copy_from_slice(left);
    buf[49..81].copy_from_slice(right);
    sha256(&buf)
}

/// Computes the binary Merkle root over `leaves`.
pub fn merkle_root_from_leaves(leaves: &[[u8; 32]]) -> Result<[u8; 32], String> {
    if leaves.is_empty() {
        return Err("cannot compute Merkle root of zero leaves".into());
    }
    let mut level: Vec<[u8; 32]> = leaves.to_vec();
    while level.len() > 1 {
        let mut next = Vec::with_capacity(level.len().div_ceil(2));
        let mut i = 0;
        while i + 1 < level.len() {
            next.push(node_hash(&level[i], &level[i + 1]));
            i += 2;
        }
        if i < level.len() {
            next.push(level[i]);
        }
        level = next;
    }
    Ok(level[0])
}

/// Splits `data` into raw pieces of size `piece_size` (`1 <= piece_size <= MAX_PIECE`).
pub fn chunk_bytes(data: &[u8], piece_size: u32) -> Result<Vec<Vec<u8>>, String> {
    if data.is_empty() {
        return Err("empty file is refused".into());
    }
    if piece_size == 0 || (piece_size as usize) > MAX_PIECE {
        return Err(format!(
            "piece_size must be in 1..={MAX_PIECE}, got {piece_size}"
        ));
    }
    let p = piece_size as usize;
    let total = data.len().div_ceil(p);
    if total > MAX_PIECES as usize {
        return Err(format!(
            "file needs {total} pieces at piece_size {piece_size}, exceeding MAX_PIECES ({MAX_PIECES})"
        ));
    }
    Ok(data.chunks(p).map(<[u8]>::to_vec).collect())
}

/// Chunks `data` with `piece_size`, computes every leaf hash, the Merkle root, and the
/// whole-file SHA-256 digest.
pub fn build_bundle(data: &[u8], piece_size: u32) -> Result<ChunkBundle, String> {
    let pieces = chunk_bytes(data, piece_size)?;
    let total = u32::try_from(pieces.len()).map_err(|_| "piece count overflow".to_string())?;
    let total_size = u64::try_from(data.len()).map_err(|_| "file size overflow".to_string())?;
    let leaves: Vec<[u8; 32]> = pieces
        .iter()
        .enumerate()
        .map(|(i, piece)| leaf_hash(u32::try_from(i).expect("fits in u32"), piece))
        .collect();
    let root = merkle_root_from_leaves(&leaves)?;
    let file_sha256 = sha256(data);
    Ok(ChunkBundle {
        root,
        file_sha256,
        total_size,
        piece_size,
        total,
        pieces,
        leaves,
    })
}

/// A file made ready for upload: the stored bytes (the file, or its zstd stream) cut into
/// pieces, plus what the manifest needs about the original.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub bundle: ChunkBundle,
    pub encoding: u8,
    pub original_size: u64,
    pub original_sha256: [u8; 32],
}

impl Prepared {
    pub fn manifest(
        &self,
        version: u8,
        filename: String,
        mime: String,
        piece_txs: Vec<[u8; 32]>,
    ) -> Result<Manifest, String> {
        let m = Manifest {
            version,
            root: self.bundle.root,
            total_size: self.bundle.total_size,
            piece_size: self.bundle.piece_size,
            total: self.bundle.total,
            file_sha256: self.original_sha256,
            filename,
            mime,
            piece_txs,
            encoding: self.encoding,
            original_size: self.original_size,
        };
        validate_manifest(&m)?;
        Ok(m)
    }
}

/// Prepares `original` for upload with `encoding` (zstd needs the `zstd` feature).
pub fn prepare(original: &[u8], piece_size: u32, encoding: u8) -> Result<Prepared, String> {
    if original.is_empty() {
        return Err("empty file is refused".into());
    }
    let stored = match encoding {
        ENCODING_NONE => None,
        ENCODING_ZSTD => Some(zstd_compress(original)?),
        other => return Err(format!("unknown encoding {other}")),
    };
    let bundle = build_bundle(stored.as_deref().unwrap_or(original), piece_size)?;
    let original_sha256 = if stored.is_some() {
        sha256(original)
    } else {
        bundle.file_sha256
    };
    Ok(Prepared {
        bundle,
        encoding,
        original_size: original.len() as u64,
        original_sha256,
    })
}

/// Compresses a whole file with zstd at [`ZSTD_LEVEL`].
#[cfg(feature = "zstd")]
pub fn zstd_compress(original: &[u8]) -> Result<Vec<u8>, String> {
    zstd::bulk::compress(original, ZSTD_LEVEL).map_err(|e| format!("zstd compression failed: {e}"))
}

/// Compresses a whole file with zstd at [`ZSTD_LEVEL`] (not built: no `zstd` feature).
#[cfg(not(feature = "zstd"))]
pub fn zstd_compress(_original: &[u8]) -> Result<Vec<u8>, String> {
    Err("this build has no zstd support (feature `zstd`)".into())
}

/// Decompresses a zstd stream, refusing to produce more than `cap` bytes (zip-bomb guard).
#[cfg(feature = "zstd")]
pub fn zstd_decompress_capped(stored: &[u8], cap: u64) -> Result<Vec<u8>, String> {
    use std::io::Read as _;
    let decoder = zstd::stream::read::Decoder::new(stored).map_err(|e| format!("zstd: {e}"))?;
    let mut out = Vec::new();
    decoder
        .take(cap.saturating_add(1))
        .read_to_end(&mut out)
        .map_err(|e| format!("zstd decompression failed: {e}"))?;
    if out.len() as u64 > cap {
        return Err(format!(
            "zstd stream decompresses to more than original_size ({cap} bytes): refused"
        ));
    }
    Ok(out)
}

/// Decompresses a zstd stream (not built: no `zstd` feature).
#[cfg(not(feature = "zstd"))]
pub fn zstd_decompress_capped(_stored: &[u8], _cap: u64) -> Result<Vec<u8>, String> {
    Err("this build has no zstd support (feature `zstd`): cannot read an encoding 1 file".into())
}

// --- validation & verification --------------------------------------------------------------

/// Cheap structural validation of a `Piece` instruction (also enforced on-chain).
pub fn validate_piece(index: u32, total: u32, data: &[u8]) -> Result<(), String> {
    if total == 0 || total > MAX_PIECES {
        return Err(format!("total must be in 1..={MAX_PIECES}, got {total}"));
    }
    if index >= total {
        return Err(format!(
            "piece index {index} must be less than total {total}"
        ));
    }
    if data.is_empty() {
        return Err("piece data must not be empty".into());
    }
    if data.len() > MAX_PIECE {
        return Err(format!(
            "piece data length {} exceeds MAX_PIECE ({MAX_PIECE})",
            data.len()
        ));
    }
    Ok(())
}

/// Cheap structural validation of a `Manifest` instruction (also enforced on-chain).
pub fn validate_manifest(m: &Manifest) -> Result<(), String> {
    let max_piece = match m.version {
        VERSION_1 => {
            if m.encoding != ENCODING_NONE || m.original_size != m.total_size {
                return Err(
                    "a version 1 manifest has no encoding: encoding must be 0 and original_size == total_size"
                        .into(),
                );
            }
            MAX_PIECE_V1
        }
        VERSION_2 => {
            match m.encoding {
                ENCODING_NONE if m.original_size != m.total_size => {
                    return Err(format!(
                        "encoding 0 stores the file as is: original_size ({}) must equal total_size ({})",
                        m.original_size, m.total_size
                    ));
                }
                ENCODING_NONE | ENCODING_ZSTD => {}
                other => return Err(format!("unknown encoding {other} (0 = none, 1 = zstd)")),
            }
            if m.original_size == 0 || m.original_size > MAX_ORIGINAL_SIZE {
                return Err(format!(
                    "original_size must be in 1..={MAX_ORIGINAL_SIZE}, got {}",
                    m.original_size
                ));
            }
            MAX_PIECE
        }
        other => {
            return Err(format!(
                "unsupported manifest version {other}, expected {VERSION_1} or {VERSION_2}"
            ))
        }
    };
    if m.total_size == 0 {
        return Err("empty file is refused (total_size must be > 0)".into());
    }
    if m.piece_size == 0 || (m.piece_size as usize) > max_piece {
        return Err(format!(
            "piece_size must be in 1..={max_piece} for version {}, got {}",
            m.version, m.piece_size
        ));
    }
    if m.total == 0 || m.total > MAX_PIECES {
        return Err(format!(
            "total must be in 1..={MAX_PIECES}, got {}",
            m.total
        ));
    }
    let expected_total = m.total_size.div_ceil(u64::from(m.piece_size));
    if expected_total != u64::from(m.total) {
        return Err(format!(
            "total ({}) does not match ceil(total_size {} / piece_size {}) = {expected_total}",
            m.total, m.total_size, m.piece_size
        ));
    }
    if m.piece_txs.len() != m.total as usize {
        return Err(format!(
            "piece_txs length ({}) must equal total ({})",
            m.piece_txs.len(),
            m.total
        ));
    }
    if m.filename.len() > MAX_FILENAME {
        return Err(format!(
            "filename length {} exceeds MAX_FILENAME ({MAX_FILENAME})",
            m.filename.len()
        ));
    }
    if m.filename.chars().any(char::is_control) {
        return Err("filename must not contain control characters".into());
    }
    if m.mime.len() > MAX_MIME {
        return Err(format!(
            "mime length {} exceeds MAX_MIME ({MAX_MIME})",
            m.mime.len()
        ));
    }
    if m.mime.chars().any(char::is_control) {
        return Err("mime must not contain control characters".into());
    }
    Ok(())
}

/// Verifies raw piece payloads in order `0..manifest.total` against `manifest`.
pub fn verify_raw_pieces(manifest: &Manifest, pieces: &[&[u8]]) -> Result<Vec<u8>, String> {
    validate_manifest(manifest)?;
    if pieces.len() != manifest.total as usize {
        return Err(format!(
            "expected {} pieces, got {}",
            manifest.total,
            pieces.len()
        ));
    }
    let p = manifest.piece_size as usize;
    let last_idx = (manifest.total - 1) as usize;
    let expected_last_len = usize::try_from(
        manifest.total_size - u64::from(manifest.total - 1) * u64::from(manifest.piece_size),
    )
    .map_err(|_| "last piece length overflow".to_string())?;

    let mut leaves = Vec::with_capacity(pieces.len());
    let mut assembled = Vec::with_capacity(
        usize::try_from(manifest.total_size).map_err(|_| "total_size overflow".to_string())?,
    );

    for (i, piece) in pieces.iter().enumerate() {
        let expected_len = if i == last_idx { expected_last_len } else { p };
        if piece.len() != expected_len {
            return Err(format!(
                "piece {i} length is {}, expected {expected_len}",
                piece.len()
            ));
        }
        let idx = u32::try_from(i).expect("total <= MAX_PIECES fits in u32");
        leaves.push(leaf_hash(idx, piece));
        assembled.extend_from_slice(piece);
    }

    let computed_root = merkle_root_from_leaves(&leaves)?;
    if computed_root != manifest.root {
        return Err(format!(
            "Merkle root mismatch: computed {}, manifest has {}",
            hex_encode(&computed_root),
            hex_encode(&manifest.root)
        ));
    }

    if assembled.len() as u64 != manifest.total_size {
        return Err(format!(
            "reassembled size {} does not match manifest total_size {}",
            assembled.len(),
            manifest.total_size
        ));
    }

    decode_stored(manifest, assembled)
}

/// Turns verified stored bytes back into the original file.
pub fn decode_stored(manifest: &Manifest, stored: Vec<u8>) -> Result<Vec<u8>, String> {
    let assembled = match manifest.encoding {
        ENCODING_NONE => stored,
        ENCODING_ZSTD => zstd_decompress_capped(&stored, manifest.original_size)?,
        other => return Err(format!("unknown encoding {other}")),
    };
    if assembled.len() as u64 != manifest.original_size {
        return Err(format!(
            "decoded size {} does not match manifest original_size {}",
            assembled.len(),
            manifest.original_size
        ));
    }

    let computed_sha = sha256(&assembled);
    if computed_sha != manifest.file_sha256 {
        return Err(format!(
            "file SHA-256 mismatch: computed {}, manifest has {}",
            hex_encode(&computed_sha),
            hex_encode(&manifest.file_sha256)
        ));
    }

    Ok(assembled)
}

/// Verifies decoded `Piece` instructions in order `0..manifest.total` against `manifest` and
/// returns the verified raw file bytes.
pub fn verify_and_reassemble(manifest: &Manifest, pieces: &[PieceData]) -> Result<Vec<u8>, String> {
    validate_manifest(manifest)?;
    if pieces.len() != manifest.total as usize {
        return Err(format!(
            "expected {} pieces, got {}",
            manifest.total,
            pieces.len()
        ));
    }
    let mut raw_slices = Vec::with_capacity(pieces.len());
    for (i, piece) in pieces.iter().enumerate() {
        let expected_idx = u32::try_from(i).expect("total <= MAX_PIECES fits in u32");
        if piece.root != manifest.root {
            return Err(format!(
                "piece {i} root mismatch: piece has {}, manifest has {}",
                hex_encode(&piece.root),
                hex_encode(&manifest.root)
            ));
        }
        if piece.index != expected_idx {
            return Err(format!(
                "piece out of order at slot {i}: piece claims index {}",
                piece.index
            ));
        }
        if piece.total != manifest.total {
            return Err(format!(
                "piece {i} claims total {}, manifest has {}",
                piece.total, manifest.total
            ));
        }
        validate_piece(piece.index, piece.total, &piece.data)?;
        raw_slices.push(piece.data.as_slice());
    }
    verify_raw_pieces(manifest, &raw_slices)
}

// --- on-chain program entrypoint ------------------------------------------------------------

#[must_use]
pub fn handle(input: &ReceiveInput, instruction: Instruction) -> Response {
    assert!(
        input.from.is_none(),
        "lez-chunk instructions must be the transaction's root message"
    );
    assert!(input.is_authorized(), "the sender must sign");

    match instruction {
        Instruction::Piece {
            root: _,
            index,
            total,
            data,
        } => {
            validate_piece(index, total, &data).unwrap_or_else(|reason| panic!("{reason}"));
        }
        Instruction::Manifest(manifest) => {
            validate_manifest(&manifest).unwrap_or_else(|reason| panic!("{reason}"));
        }
    }

    Response::keep_state()
}

const TAG_PIECE: u8 = 0;
const TAG_MANIFEST: u8 = 1;
const PIECE_HEADER_LEN: usize = 32 + 4 + 4 + 4;

#[must_use]
pub fn handle_raw(input: &ReceiveInput) -> Response {
    assert!(
        input.from.is_none(),
        "lez-chunk instructions must be the transaction's root message"
    );
    assert!(input.is_authorized(), "the sender must sign");
    check_message(&input.message);
    Response::keep_state()
}

pub fn check_message(message: &[u8]) {
    let (&tag, payload) = message.split_first().expect("message must not be empty");

    match tag {
        TAG_PIECE => {
            assert!(
                payload.len() >= PIECE_HEADER_LEN,
                "truncated Piece message: expected at least {PIECE_HEADER_LEN} header bytes, got {}",
                payload.len()
            );
            let (header, data) = payload.split_at(PIECE_HEADER_LEN);
            let index = u32::from_le_bytes(header[32..36].try_into().expect("4-byte index"));
            let total = u32::from_le_bytes(header[36..40].try_into().expect("4-byte total"));
            let data_len =
                u32::from_le_bytes(header[40..44].try_into().expect("4-byte data length"));
            let expected_len = usize::try_from(data_len).expect("piece data length fits in usize");
            assert_eq!(
                data.len(),
                expected_len,
                "Piece data length mismatch: prefix declares {expected_len} bytes, message has {} bytes",
                data.len()
            );
            validate_piece(index, total, data).unwrap_or_else(|reason| panic!("{reason}"));
        }
        TAG_MANIFEST => {
            let manifest: Manifest =
                borsh::from_slice(payload).expect("Manifest message must decode from borsh");
            validate_manifest(&manifest).unwrap_or_else(|reason| panic!("{reason}"));
        }
        other => panic!("unknown Instruction tag: {other}"),
    }
}

pub const KEEP_STATE_RESPONSE: [u8; 17] = [0; 17];
const ACTOR_LEN: usize = 64;
const BAD_INPUT: &str = "receive input must be valid borsh";

fn take<'a>(frame: &'a [u8], pos: &mut usize, n: usize) -> &'a [u8] {
    let end = pos.checked_add(n).expect(BAD_INPUT);
    let out = frame.get(*pos..end).expect(BAD_INPUT);
    *pos = end;
    out
}

fn take_len(frame: &[u8], pos: &mut usize) -> usize {
    let bytes: [u8; 4] = take(frame, pos, 4).try_into().expect("4 bytes");
    usize::try_from(u32::from_le_bytes(bytes)).expect(BAD_INPUT)
}

pub fn lean_check(frame: &[u8]) {
    let mut pos = 0;
    let receiver = take(frame, &mut pos, ACTOR_LEN);
    let from_tag = take(frame, &mut pos, 1)[0];
    assert!(
        from_tag == 0,
        "lez-chunk instructions must be the transaction's root message"
    );
    let grant_count = take_len(frame, &mut pos);
    let grants = take(
        frame,
        &mut pos,
        grant_count.checked_mul(ACTOR_LEN).expect(BAD_INPUT),
    );
    let pre_state_len = take_len(frame, &mut pos);
    let _pre_state = take(frame, &mut pos, pre_state_len);
    let message_len = take_len(frame, &mut pos);
    let message = take(frame, &mut pos, message_len);
    assert!(pos == frame.len(), "{BAD_INPUT}: not all bytes read");

    let mut authorized = false;
    let mut previous: Option<&[u8]> = None;
    for grant in grants.chunks_exact(ACTOR_LEN) {
        if let Some(prev) = previous {
            assert!(prev < grant, "{BAD_INPUT}: grants not in ascending order");
        }
        authorized |= grant == receiver;
        previous = Some(grant);
    }
    assert!(authorized, "the sender must sign");

    check_message(message);
}

pub fn lean_buffer_len(frame_len: usize) -> usize {
    frame_len
        .checked_add(4 + KEEP_STATE_RESPONSE.len())
        .expect("frame length overflow")
}

pub fn lean_finish(buf: &mut Vec<u8>) {
    assert!(
        buf.len() >= 4,
        "lean buffer must reserve the 4-byte length prefix"
    );
    lean_check(&buf[4..]);
    let payload_len = (buf.len() - 4)
        .checked_add(KEEP_STATE_RESPONSE.len())
        .expect("length overflow");
    let prefix = u32::try_from(payload_len).expect("frame payload length must fit in u32");
    buf[..4].copy_from_slice(&prefix.to_le_bytes());
    buf.extend_from_slice(&KEEP_STATE_RESPONSE);
}

pub fn reference_journal(frame: &[u8]) -> Vec<u8> {
    let input: ReceiveInput = borsh::from_slice(frame).expect("receive input must be valid borsh");
    let transition = handle_raw(&input).into_transition(input);
    lee_core::to_borsh_frame(&transition)
}

pub fn lean_journal(frame: &[u8]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(lean_buffer_len(frame.len()));
    buf.extend_from_slice(&[0; 4]);
    buf.extend_from_slice(frame);
    lean_finish(&mut buf);
    buf
}

// --- hex helpers ----------------------------------------------------------------------------

#[must_use]
pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

pub fn hex_decode(s: &str) -> Result<Vec<u8>, String> {
    let s = s
        .strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .unwrap_or(s);
    if !s.len().is_multiple_of(2) {
        return Err(format!("odd-length hex string ({} chars)", s.len()));
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

pub fn hex_decode_32(s: &str) -> Result<[u8; 32], String> {
    let bytes = hex_decode(s)?;
    if bytes.len() != 32 {
        return Err(format!(
            "expected 32 bytes (64 hex chars), got {} bytes",
            bytes.len()
        ));
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    Ok(out)
}

fn hex_nibble(b: u8) -> Result<u8, String> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(format!("invalid hex character {:?}", b as char)),
    }
}

// --- lez-chunk CID (CIDv1, multicodec 0x300c01, sha2-256, base58btc) ------------------------

const B58_ALPHABET: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

fn b58_value(b: u8) -> Result<u8, String> {
    match b {
        b'1'..=b'9' => Ok(b - b'1'),
        b'A'..=b'H' => Ok(b - b'A' + 9),
        b'J'..=b'N' => Ok(b - b'J' + 17),
        b'P'..=b'Z' => Ok(b - b'P' + 22),
        b'a'..=b'k' => Ok(b - b'a' + 33),
        b'm'..=b'z' => Ok(b - b'm' + 44),
        _ => Err(format!("invalid base58btc character {:?}", b as char)),
    }
}

fn base58_encode(bytes: &[u8]) -> String {
    let zeros = bytes.iter().take_while(|&&b| b == 0).count();
    let mut digits: Vec<u8> = Vec::new();
    for &b in bytes {
        let mut carry = u32::from(b);
        for d in &mut digits {
            carry += u32::from(*d) << 8;
            *d = (carry % 58) as u8;
            carry /= 58;
        }
        while carry > 0 {
            digits.push((carry % 58) as u8);
            carry /= 58;
        }
    }
    let mut out = String::with_capacity(zeros + digits.len());
    for _ in 0..zeros {
        out.push('1');
    }
    for &d in digits.iter().rev() {
        out.push(B58_ALPHABET[usize::from(d)] as char);
    }
    out
}

fn base58_decode(s: &str) -> Result<Vec<u8>, String> {
    if s.is_empty() {
        return Err("empty base58btc payload".into());
    }
    let zeros = s.bytes().take_while(|&b| b == b'1').count();
    let mut bytes: Vec<u8> = Vec::new();
    for ch in s.bytes() {
        let val = b58_value(ch)?;
        let mut carry = u32::from(val);
        for b in &mut bytes {
            carry += u32::from(*b) * 58;
            *b = (carry & 0xff) as u8;
            carry >>= 8;
        }
        while carry > 0 {
            bytes.push((carry & 0xff) as u8);
            carry >>= 8;
        }
    }
    let mut out = Vec::with_capacity(zeros + bytes.len());
    out.resize(zeros, 0);
    out.extend(bytes.iter().rev());
    Ok(out)
}

fn uvarint_decode(bytes: &[u8], offset: usize) -> Result<(u64, usize), String> {
    let mut value: u64 = 0;
    let mut shift: u32 = 0;
    let mut pos = offset;
    while pos < bytes.len() {
        let b = bytes[pos];
        pos += 1;
        if shift >= 63 {
            return Err("uvarint overflow".into());
        }
        if shift > 0 && b == 0 {
            return Err("non-minimal uvarint".into());
        }
        value |= u64::from(b & 0x7f) << shift;
        if (b & 0x80) == 0 {
            return Ok((value, pos));
        }
        shift += 7;
    }
    Err("truncated uvarint".into())
}

#[must_use]
pub fn encode_cid(manifest_tx_hash: &[u8; 32]) -> String {
    let mut raw = [0u8; 39];
    raw[..CID_PREFIX.len()].copy_from_slice(&CID_PREFIX);
    raw[CID_PREFIX.len()..].copy_from_slice(manifest_tx_hash);
    format!("z{}", base58_encode(&raw))
}

pub fn decode_cid(cid: &str) -> Result<[u8; 32], String> {
    let trimmed = cid.trim();
    let Some(body) = trimmed.strip_prefix('z') else {
        return Err("expected a base58btc CID starting with 'z'".into());
    };
    let raw = base58_decode(body)?;
    let (version, pos) = uvarint_decode(&raw, 0)?;
    if version != CID_VERSION {
        return Err(format!("expected CIDv1, got version {version}"));
    }
    let (codec, pos) = uvarint_decode(&raw, pos)?;
    if codec != LEZ_CHUNK_CODEC {
        return Err(format!(
            "expected lez-chunk multicodec 0x{LEZ_CHUNK_CODEC:x}, got 0x{codec:x}"
        ));
    }
    let (hash_code, pos) = uvarint_decode(&raw, pos)?;
    if hash_code != SHA2_256_CODE {
        return Err(format!(
            "expected sha2-256 multihash (0x12), got 0x{hash_code:x}"
        ));
    }
    let (hash_len, pos) = uvarint_decode(&raw, pos)?;
    if hash_len != 32 {
        return Err(format!("expected 32-byte sha2-256 digest, got {hash_len}"));
    }
    if raw.len().saturating_sub(pos) != 32 {
        return Err(format!(
            "expected 32 digest bytes in CID, got {}",
            raw.len().saturating_sub(pos)
        ));
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&raw[pos..pos + 32]);
    Ok(out)
}

#[must_use]
pub fn pattern_mod251(size: usize) -> Vec<u8> {
    (0..size).map(|i| (i % 251) as u8).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use lee_core::account::{AccountId, Actor};
    use serde::Deserialize;

    use super::*;

    const PROGRAM: AccountId = AccountId::new([0x42; 32]);
    const ALICE: AccountId = AccountId::new([0x01; 32]);

    fn root_input(signer: AccountId, authorized: bool, instruction: &Instruction) -> ReceiveInput {
        let receiver = Actor::new(signer, PROGRAM);
        ReceiveInput {
            receiver,
            from: None,
            grants: authorized.then_some(receiver).into_iter().collect(),
            pre_state: Default::default(),
            message: borsh::to_vec(instruction).expect("borsh"),
        }
    }

    fn make_manifest_and_pieces(data: &[u8], piece_size: u32) -> (Manifest, Vec<PieceData>) {
        let bundle = build_bundle(data, piece_size).expect("valid bundle");
        let piece_txs: Vec<[u8; 32]> = (0..bundle.total)
            .map(|i| sha256(&format!("mock-tx-{i}").into_bytes()))
            .collect();
        let manifest = Manifest {
            version: VERSION_1,
            root: bundle.root,
            total_size: bundle.total_size,
            piece_size: bundle.piece_size,
            total: bundle.total,
            file_sha256: bundle.file_sha256,
            filename: "sample.bin".into(),
            mime: "application/octet-stream".into(),
            piece_txs,
            encoding: ENCODING_NONE,
            original_size: bundle.total_size,
        };
        let pieces: Vec<PieceData> = bundle
            .pieces
            .into_iter()
            .enumerate()
            .map(|(i, data)| PieceData {
                root: bundle.root,
                index: u32::try_from(i).unwrap(),
                total: bundle.total,
                data,
            })
            .collect();
        (manifest, pieces)
    }

    #[derive(Deserialize)]
    struct VectorsFile {
        vectors: Vec<VectorEntry>,
        tamper_cases: Vec<TamperCase>,
        v1_manifests: Vec<V1ManifestVector>,
        v2_vectors: Vec<V2Vector>,
    }

    #[derive(Deserialize)]
    struct VectorEntry {
        name: String,
        piece_size: u32,
        data_hex: Option<String>,
        pattern: Option<String>,
        size: Option<usize>,
        expect_error: Option<String>,
        expected_total: Option<u32>,
        expected_pieces_hex: Option<Vec<String>>,
        file_sha256: Option<String>,
        leaves: Option<Vec<String>>,
        root: Option<String>,
    }

    #[derive(Deserialize)]
    struct TamperCase {
        name: String,
        vector: String,
        kind: String,
        order: Option<Vec<usize>>,
        drop_index: Option<usize>,
        piece: Option<usize>,
        offset: Option<usize>,
    }

    #[derive(Deserialize)]
    struct V1ManifestVector {
        vector: String,
        manifest_hex: String,
    }

    #[derive(Deserialize)]
    struct V2Vector {
        name: String,
        version: u8,
        encoding: u8,
        piece_size: u32,
        original_hex: String,
        stored_hex: String,
        original_size: u64,
        total_size: u64,
        expected_total: u32,
        file_sha256: String,
        leaves: Vec<String>,
        root: String,
        filename: String,
        mime: String,
        manifest_hex: String,
    }

    fn load_vectors() -> VectorsFile {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("vectors.json");
        let text = std::fs::read_to_string(&path).expect("read vectors.json");
        serde_json::from_str(&text).expect("parse vectors.json")
    }

    fn vector_bytes(v: &VectorEntry) -> Vec<u8> {
        if let Some(hex) = &v.data_hex {
            hex_decode(hex).expect("valid hex")
        } else {
            let size = v.size.expect("pattern size");
            match v.pattern.as_deref() {
                Some("mod251") => pattern_mod251(size),
                other => panic!("unknown pattern {other:?}"),
            }
        }
    }

    fn mock_txs(n: u32) -> Vec<[u8; 32]> {
        (0..n)
            .map(|i| sha256(&format!("mock-tx-{i}").into_bytes()))
            .collect()
    }

    #[test]
    fn vectors_json_v1_v2_and_tamper_cases() {
        let file = load_vectors();
        let mut built: BTreeMap<String, (Manifest, Vec<PieceData>)> = BTreeMap::new();

        for v in &file.vectors {
            let data = vector_bytes(v);
            if let Some(expected_err) = &v.expect_error {
                let err = build_bundle(&data, v.piece_size).unwrap_err();
                assert!(err.to_lowercase().contains(&expected_err.to_lowercase()));
                continue;
            }
            let bundle = build_bundle(&data, v.piece_size).unwrap();
            if let Some(t) = v.expected_total {
                assert_eq!(bundle.total, t);
            }
            if let Some(ep) = &v.expected_pieces_hex {
                let actual: Vec<String> = bundle.pieces.iter().map(|p| hex_encode(p)).collect();
                assert_eq!(&actual, ep);
            }
            if let Some(sha) = &v.file_sha256 {
                assert_eq!(hex_encode(&bundle.file_sha256), *sha);
            }
            if let Some(leaves) = &v.leaves {
                let actual: Vec<String> = bundle.leaves.iter().map(|l| hex_encode(l)).collect();
                assert_eq!(&actual, leaves);
            }
            if let Some(root) = &v.root {
                assert_eq!(hex_encode(&bundle.root), *root);
            }
            let (manifest, pieces) = make_manifest_and_pieces(&data, v.piece_size);
            assert_eq!(verify_and_reassemble(&manifest, &pieces).unwrap(), data);
            built.insert(v.name.clone(), (manifest, pieces));
        }

        for mv in &file.v1_manifests {
            let (manifest, _) = built.get(&mv.vector).unwrap();
            let bytes = borsh::to_vec(&Instruction::Manifest(manifest.clone())).unwrap();
            assert_eq!(hex_encode(&bytes), mv.manifest_hex);
        }

        for tc in &file.tamper_cases {
            let (manifest, pieces) = built.get(&tc.vector).unwrap();
            match tc.kind.as_str() {
                "reorder" => {
                    let order = tc.order.as_ref().unwrap();
                    let mutated: Vec<PieceData> =
                        order.iter().map(|&idx| pieces[idx].clone()).collect();
                    assert!(verify_and_reassemble(manifest, &mutated).is_err());
                }
                "drop" => {
                    let mut mutated = pieces.clone();
                    mutated.remove(tc.drop_index.unwrap());
                    assert!(verify_and_reassemble(manifest, &mutated).is_err());
                }
                "flip_byte" => {
                    let mut mutated = pieces.clone();
                    mutated[tc.piece.unwrap()].data[tc.offset.unwrap()] ^= 0x01;
                    assert!(verify_and_reassemble(manifest, &mutated).is_err());
                }
                other => panic!("unknown tamper kind {other:?}"),
            }
        }

        for v in &file.v2_vectors {
            let original = hex_decode(&v.original_hex).unwrap();
            let stored = hex_decode(&v.stored_hex).unwrap();
            let bundle = build_bundle(&stored, v.piece_size).unwrap();
            assert_eq!(bundle.total, v.expected_total);
            assert_eq!(hex_encode(&bundle.root), v.root);
            let ix: Instruction = borsh::from_slice(&hex_decode(&v.manifest_hex).unwrap()).unwrap();
            let Instruction::Manifest(m) = ix else {
                panic!("not a manifest");
            };
            assert_eq!(m.version, v.version);
            assert_eq!(m.encoding, v.encoding);
            assert_eq!(m.total_size, v.total_size);
            assert_eq!(m.original_size, v.original_size);
            assert_eq!(hex_encode(&m.file_sha256), v.file_sha256);
            assert_eq!(m.filename, v.filename);
            assert_eq!(m.mime, v.mime);
            let pieces: Vec<PieceData> = bundle
                .pieces
                .iter()
                .enumerate()
                .map(|(i, d)| PieceData {
                    root: bundle.root,
                    index: i as u32,
                    total: bundle.total,
                    data: d.clone(),
                })
                .collect();
            assert_eq!(verify_and_reassemble(&m, &pieces).unwrap(), original);
            let prepared = prepare(&original, v.piece_size, v.encoding).unwrap();
            let pm = prepared
                .manifest(
                    VERSION_2,
                    v.filename.clone(),
                    v.mime.clone(),
                    mock_txs(prepared.bundle.total),
                )
                .unwrap();
            let ppieces: Vec<PieceData> = prepared
                .bundle
                .pieces
                .iter()
                .enumerate()
                .map(|(i, d)| PieceData {
                    root: pm.root,
                    index: i as u32,
                    total: pm.total,
                    data: d.clone(),
                })
                .collect();
            assert_eq!(verify_and_reassemble(&pm, &ppieces).unwrap(), original);
        }
    }

    #[test]
    fn cid_pinned_and_roundtrip() {
        let hash =
            hex_decode_32("582c077edf5fa6cef0ae8fcb53d6784d45f26560fff9a1d2003dfb6b802509e5")
                .unwrap();
        let expected_cid = "zz3MgqSM51NLftJAXR78DJxXHjVKvugoDyb1fcqPqWemgNZVEAxNp";
        assert_eq!(encode_cid(&hash), expected_cid);
        assert_eq!(decode_cid(expected_cid).unwrap(), hash);
        assert!(decode_cid("").is_err());
        assert!(decode_cid("z").is_err());
    }

    #[test]
    fn zip_bomb_and_handler_smoke() {
        let bomb = zstd_compress(&vec![0u8; 2 << 20]).unwrap();
        assert!(zstd_decompress_capped(&bomb, 1000).is_err());
        assert_eq!(
            zstd_decompress_capped(&bomb, 2 << 20).unwrap().len(),
            2 << 20
        );

        let (manifest, pieces) = make_manifest_and_pieces(b"hello lez-chunk", 8);
        for p in pieces {
            let ix = Instruction::Piece {
                root: p.root,
                index: p.index,
                total: p.total,
                data: p.data,
            };
            let input = root_input(ALICE, true, &ix);
            let frame = borsh::to_vec(&input).unwrap();
            assert_eq!(reference_journal(&frame), lean_journal(&frame));
        }
        let m_input = root_input(ALICE, true, &Instruction::Manifest(manifest));
        let m_frame = borsh::to_vec(&m_input).unwrap();
        assert_eq!(reference_journal(&m_frame), lean_journal(&m_frame));
    }
}
