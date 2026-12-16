// SPDX-License-Identifier: MIT OR Apache-2.0
//! Wire types and PDA derivations for the deployed `lez_nft` v3 NFT program on LEZ v0.4.1
//! (official testnet program `7vU4ESwYdZC7TjBV6gmyP9TfLZHYm9qRLce5JcfRx3po`).
//!
//! Matches `lez_nft_core` (`VERSION = 3`) byte for byte, including the Borsh vectors in
//! `lez_nft` SPEC §7:
//! - `PrivateDeed`: fixed 73 bytes (`03 || collection_id(32) || token_id(32) || expires(8 LE)`),
//!   stored at private PDA `for_private_pda(NFT_PROGRAM, deed_seed(token_id), npk, vpk)`.
//! - `Message::ReadState`: 1 byte (`0x03`), returning `StateReply` with lent grants.

use borsh::{BorshDeserialize, BorshSerialize};
use gate_core::Sha256;
use lee_core::{
    account::AccountId, encryption::ViewingPublicKey, program::PdaSeed, NullifierPublicKey,
};

pub const VERSION: u8 = 3;
/// Fixed Borsh length of [`PrivateDeed`]: 1 + 32 + 32 + 8 = 73 bytes.
pub const PRIVATE_DEED_LEN: usize = 73;

/// Borsh discriminant of `lez_nft_core::Message::ReadState` (enum variant index 3).
pub const READ_STATE_TAG: u8 = 3;

pub const TOKEN_SEED_DOMAIN: &[u8] = b"lez-nft/v3/token/";
pub const COLLECTION_SEED_DOMAIN: &[u8] = b"lez-nft/v3/collection/";
pub const CONFIG_SEED_DOMAIN: &[u8] = b"lez-nft/v3/config";
pub const DEED_SEED_DOMAIN: &[u8] = b"lez-nft/v3/deed/";
pub const SERIAL_DOMAIN: &[u8] = b"lez-nft/v3/serial/";
pub const OWNER_TAG_DOMAIN: &[u8] = b"lez-nft/v3/owner";
pub const CREATOR_TAG_DOMAIN: &[u8] = b"lez-nft/v3/creator";
pub const LNS_OWNER_TAG_DOMAIN: &[u8] = b"logos-names/v5/owner";
pub const LNS_COLLECTION_DOMAIN: &[u8] = b"logos-names/v8/collection/";

pub type TokenId = [u8; 32];
pub type CollectionId = [u8; 32];
pub type OwnerTag = [u8; 32];

/// Private deed stored inside a `lez_nft` v3 private PDA (`deed_address`) for LP-0001
/// zero-knowledge collection-membership proofs via `Message::ReadState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct PrivateDeed {
    pub version: u8,
    pub collection_id: CollectionId,
    pub token_id: TokenId,
    pub expires: u64,
}

impl PrivateDeed {
    /// Strict decode of a version-3 `PrivateDeed`: exactly 73 bytes and `version == 3`.
    #[must_use]
    pub fn decode_strict(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != PRIVATE_DEED_LEN {
            return None;
        }
        let deed: Self = borsh::from_slice(bytes).ok()?;
        (deed.version == VERSION).then_some(deed)
    }
}

/// Wire encoding of `lez_nft_core::Message::ReadState` (single byte `0x03`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadStateMessage;

impl BorshSerialize for ReadStateMessage {
    fn serialize<W: std::io::Write>(&self, writer: &mut W) -> std::io::Result<()> {
        READ_STATE_TAG.serialize(writer)
    }
}

impl BorshDeserialize for ReadStateMessage {
    fn deserialize_reader<R: std::io::Read>(reader: &mut R) -> std::io::Result<Self> {
        let tag = u8::deserialize_reader(reader)?;
        if tag != READ_STATE_TAG {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "expected lez_nft Message::ReadState tag 3",
            ));
        }
        Ok(Self)
    }
}

/// Who a `lez_nft` v3 collection's sales pay.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum Payee {
    Public(AccountId),
    Private { npk: [u8; 32], vpk: Vec<u8> },
}

/// Binding between an [`NftRecord`] and an external registry authority (e.g. LNS).
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct LinkedAuthority {
    pub program: AccountId,
    pub authority_actor: AccountId,
    pub target: [u8; 32],
    pub record_actor: AccountId,
}

/// Authorized external authority entry inside `lez_nft` v3 `Config`.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct AuthorizedProgram {
    pub program: AccountId,
    pub collection_id: Option<CollectionId>,
}

/// Public token record stored at [`token_address`].
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct NftRecord {
    pub version: u8,
    pub token_id: TokenId,
    pub owner: OwnerTag,
    pub collection: Option<(CollectionId, u32)>,
    pub content: Vec<u8>,
    pub sealed: Vec<u8>,
    pub linked: Option<LinkedAuthority>,
    pub shielded: bool,
    pub expires: u64,
    pub frozen: bool,
    pub deed_account: Option<AccountId>,
}

/// Public collection record stored at [`collection_address`].
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct CollectionRecord {
    pub version: u8,
    pub collection_id: CollectionId,
    pub creator: OwnerTag,
    pub payee: Option<Payee>,
    pub price: u128,
    pub supply: u32,
    pub minted: u32,
    pub content: Vec<u8>,
}

/// Subset of `lez_nft_core::Instruction` (variant indices 0..=7 match `lez_nft` v3 exactly).
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum Instruction {
    /// 0
    CreateCollection {
        collection_id: CollectionId,
        payee: Option<Payee>,
        price: u128,
        supply: u32,
        content: Vec<u8>,
    },
    /// 1
    MintFromCollection {
        collection_id: CollectionId,
        serial: u32,
        price: u128,
        payee: Option<Payee>,
        payee_opening: Option<[u8; 32]>,
        owner: Option<OwnerTag>,
    },
    /// 2
    Mint {
        token_id: TokenId,
        owner: Option<OwnerTag>,
        content: Vec<u8>,
        sealed: Vec<u8>,
    },
    /// 3
    Transfer {
        token_id: TokenId,
        new_owner: OwnerTag,
        sealed: Option<Vec<u8>>,
        now: Option<u64>,
        linked_target: Option<[u8; 32]>,
    },
    /// 4
    Burn { token_id: TokenId },
    /// 5
    Shield {
        token_id: TokenId,
        deed_account: AccountId,
    },
    /// 6
    Unshield {
        token_id: TokenId,
        deed_account: AccountId,
    },
    /// 7
    Configure {
        admin: AccountId,
        authorities: Vec<AuthorizedProgram>,
    },
}

/// Wire envelope for `lez_nft_core::Message::Instruction` (`0x00 || Instruction`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstructionMessage(pub Instruction);

impl BorshSerialize for InstructionMessage {
    fn serialize<W: std::io::Write>(&self, writer: &mut W) -> std::io::Result<()> {
        0_u8.serialize(writer)?;
        self.0.serialize(writer)
    }
}

/// PDA seed for a shielded LP-0001 [`PrivateDeed`].
#[must_use]
pub fn deed_seed<H: Sha256>(token_id: &TokenId) -> PdaSeed {
    PdaSeed::new(H::hash(&[DEED_SEED_DOMAIN, token_id]))
}

/// Public PDA address for `deed_seed(token_id)` — used to reject public PDAs as deed targets.
#[must_use]
pub fn public_deed_address<H: Sha256>(program: &AccountId, token_id: &TokenId) -> AccountId {
    AccountId::for_public_pda(program, &deed_seed::<H>(token_id))
}

/// Private PDA storing [`PrivateDeed`] for `token_id` under `program` and `(npk, vpk)`.
#[must_use]
pub fn deed_address<H: Sha256>(
    program: &AccountId,
    token_id: &TokenId,
    npk: &NullifierPublicKey,
    vpk: &ViewingPublicKey,
) -> AccountId {
    AccountId::for_private_pda(program, &deed_seed::<H>(token_id), npk, vpk)
}

#[must_use]
pub fn token_seed<H: Sha256>(token_id: &TokenId) -> PdaSeed {
    PdaSeed::new(H::hash(&[TOKEN_SEED_DOMAIN, token_id]))
}

#[must_use]
pub fn token_address<H: Sha256>(program: &AccountId, token_id: &TokenId) -> AccountId {
    AccountId::for_public_pda(program, &token_seed::<H>(token_id))
}

#[must_use]
pub fn collection_seed<H: Sha256>(collection_id: &CollectionId) -> PdaSeed {
    PdaSeed::new(H::hash(&[COLLECTION_SEED_DOMAIN, collection_id]))
}

#[must_use]
pub fn collection_address<H: Sha256>(
    program: &AccountId,
    collection_id: &CollectionId,
) -> AccountId {
    AccountId::for_public_pda(program, &collection_seed::<H>(collection_id))
}

#[must_use]
pub fn config_seed<H: Sha256>() -> PdaSeed {
    PdaSeed::new(H::hash(&[CONFIG_SEED_DOMAIN]))
}

#[must_use]
pub fn config_address<H: Sha256>(program: &AccountId) -> AccountId {
    AccountId::for_public_pda(program, &config_seed::<H>())
}

#[must_use]
pub fn serial_token_id<H: Sha256>(collection_id: &CollectionId, serial: u32) -> TokenId {
    H::hash(&[SERIAL_DOMAIN, collection_id, &serial.to_le_bytes()])
}

#[must_use]
pub fn owner_tag<H: Sha256>(token_id: &TokenId, account: &AccountId) -> OwnerTag {
    H::hash(&[OWNER_TAG_DOMAIN, token_id, account.value()])
}

#[must_use]
pub fn linked_owner_tag<H: Sha256>(target: &[u8; 32], account: &AccountId) -> OwnerTag {
    H::hash(&[LNS_OWNER_TAG_DOMAIN, target, account.value()])
}

#[must_use]
pub fn lns_collection_id<H: Sha256>(registry_program: &AccountId) -> CollectionId {
    H::hash(&[LNS_COLLECTION_DOMAIN, registry_program.value()])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn borsh_vector_private_deed_matches_lez_nft_v3_spec() {
        // lez_nft SPEC §7 vector 1 (73 bytes).
        let deed = PrivateDeed {
            version: VERSION,
            collection_id: [0xCC; 32],
            token_id: [0xAA; 32],
            expires: 0x0102_0304_0506_0708,
        };
        let expected: Vec<u8> = [
            &[0x03][..],
            &[0xCC; 32],
            &[0xAA; 32],
            &[0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01],
        ]
        .concat();
        assert_eq!(expected.len(), PRIVATE_DEED_LEN);
        assert_eq!(borsh::to_vec(&deed).unwrap(), expected);
        assert_eq!(PrivateDeed::decode_strict(&expected), Some(deed));
        // Wrong version or length must fail strict decode.
        let mut wrong_ver = expected.clone();
        wrong_ver[0] = 2;
        assert_eq!(PrivateDeed::decode_strict(&wrong_ver), None);
        assert_eq!(PrivateDeed::decode_strict(&expected[..72]), None);
    }

    #[test]
    fn borsh_vector_read_state_and_transfer_match_lez_nft_v3_spec() {
        // lez_nft SPEC §7 vector 10: Message::ReadState => 0x03.
        assert_eq!(borsh::to_vec(&ReadStateMessage).unwrap(), vec![0x03]);
        assert_eq!(
            borsh::from_slice::<ReadStateMessage>(&[0x03]).unwrap(),
            ReadStateMessage
        );

        // lez_nft SPEC §7 vector 12: Message::Instruction(Instruction::Transfer) (109 bytes).
        let msg = InstructionMessage(Instruction::Transfer {
            token_id: [0xAA; 32],
            new_owner: [0xBB; 32],
            sealed: None,
            now: Some(1_000),
            linked_target: Some([0x11; 32]),
        });
        let expected: Vec<u8> = [
            &[0x00, 0x03][..],
            &[0xAA; 32],
            &[0xBB; 32],
            &[0x00],
            &[0x01],
            &[0xE8, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
            &[0x01],
            &[0x11; 32],
        ]
        .concat();
        assert_eq!(expected.len(), 109);
        assert_eq!(borsh::to_vec(&msg).unwrap(), expected);
    }
}
