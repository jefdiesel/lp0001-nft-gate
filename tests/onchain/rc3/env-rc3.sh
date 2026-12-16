# SPDX-License-Identifier: MIT OR Apache-2.0
# Point the on-chain scripts at the official LEZ v0.4.1 testnet (`networks/lez-testnet.json`).
# Exports only; every script still sources ../env.sh, which reads these.
# (Filename kept as rc3/env-rc3.sh for historical script paths; targets LEZ v0.4.1 `lez-testnet`.)
: "${LP0001_GATE_HOME:?set LP0001_GATE_HOME to this run own folder}"
: "${LP0001_REPO:?set LP0001_REPO to the repository root on this machine}"
: "${LP0001_SPEL:?set LP0001_SPEL to the spel CLI binary}"
: "${LP0001_PACKAGER:?set LP0001_PACKAGER to the risc0-packager binary}"
: "${LP0001_GUARD:?set LP0001_GUARD to the memory guard script}"
: "${LP0001_FAUCET_ENV:?set LP0001_FAUCET_ENV to the faucet wallets env file}"

export LP0001_NETWORK=${LP0001_NETWORK:-lez-testnet}
export LP0001_SEQ_RPC=${LP0001_SEQ_RPC:-https://testnet.lez.logos.co}
export LP0001_GATE_HOME LP0001_REPO LP0001_SPEL LP0001_PACKAGER
export LP0001_GUARD LP0001_FAUCET_ENV LP0001_SEQ_RPC
export LP0001_CLI=$LP0001_GATE_HOME/out/gate-cli-prove
export LP0001_REAL_PROVING=1
export LP0001_NO_TEST_PROGRAMS=1
export LP0001_SUBMISSION_LABEL=${LP0001_SUBMISSION_LABEL:-lp0001-gate/submission/lez-testnet-v041}
export LP0001_DEPLOY_NOTE=${LP0001_DEPLOY_NOTE:-"LEZ v0.4.1 official testnet deployment"}
# Deployed Logos reference NFT program on official LEZ v0.4.1 testnet (see networks/lez-testnet.json).
export LP0001_NFT=${LP0001_NFT:-DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w}
