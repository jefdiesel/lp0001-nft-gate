// SPDX-License-Identifier: MIT OR Apache-2.0
// Per-network configuration for Logos Pioneers (testnet only).
// Program, gate, consumer, zone and collection IDs live here — never hard-coded in Main.qml or logic.mjs.
// QML-safe JavaScript: no BigInt, no optional chaining, no nullish coalescing, no Java reserved words.

export var DEFAULT_NETWORK = "testnet04"

// ── Post-deploy constants for LEZ v0.4.1 testnet (gate/consumer verified on testnet) ──
export var DEPLOYED_TESTNET04 = {
    gate: "2fKQb6UL9dNxw7Cd9kamsfQiTF6hPgdwWCzV4SaE31je",
    gateImageId: "614b3d674c522c3034666e99a789c655531570334f9ce3d25f6941032cc63c1d",
    consumer: "DBsDMikoWrG3XNycqcDCHKCzezk3AGATirxnrsejxukw",
    submissionId: "a3b5bd391edabe0df1106a66dcdf16fac02f7e5c59e32c6405b4509239746daa",
    collection: "9XuNhcevJC8jh14aaHavtwVJPfGCKdWdpu62m5DEqE6b",
    collectionName: "Logos Pioneers",
    artCid: "cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw",
    chunkPrograms: [
        "Gh1qTEPBjXcSTrWFuyG5vH3WqtKYesMCHoALGCjKCRVb",
        "G6P3usoP91WiTi8ZnvtMLfPgayK5z8wCtoXqC4uJmCHE"
    ]
}

// ── Logos Pioneers Mint + Room deployment slots (fill in after deploying) ──
// Collections whose copies are drawn from their prompt (0.10.1): config -> the module that draws
// them, with `draw(prompt)` = {success, value: {width, height, pixels (base64 RGBA)}}. The same
// prompt always gives the same picture, so it needs no storing.
export var PROMPT_DRAWERS = { "8BarYWtk4qp7bnenJspmy6vKbXTeNaf5PFpRuFQArvx8": "zombies_core" }

export var PIONEERS_TESTNET04 = {
    mintProgram: "ExAMVE3LNeCgUhiSgLKot338XW8eSmSicb1SZTVUKBXN",
    // Mint v2 (copy records, 0.7.0) and mint v3 (a minter prints the copies: Finisher NFTs,
    // 0.7.2). The core's config.rs holds the same ids and is what the app reads chains with.
    mintProgramV2: "23eARzbKafnY943Ve2tyQ2rN8UTsn2TFFwsT5aY5836K",
    mintProgramV3: "7k5RtUxNEGzSGVLJMJxdNbT3mTqpwx8jZDtkKbvzxbpx",
    // Mint v4 (0.8.1): mint v3 plus a note on each copy, written by the minter (Completion NFTs).
    mintProgramV4: "2FrbT6PkM9En9ZkYV8CYxVwNXRRqibEsKvnv1PmXngP9",
    mintProgramV5: "A87cJcWrp5w4t5ttMogoz6b43TKdTnFGgcBfnAeUAjj2",
    mintProgramV6: "Go15JrG42mH6MdKfA82b27XD7sAdCRHF8GzbsKAoa6oL",
    mintSalt: "2aeb0c3cf066722b0763b65443094ce9be1b5bdb7279637cdd8beef12f38f591",
    mintStaging: "GbG6rN2rRRjUmVP3oA9Z1kBW9SaFj6oBcdWdmjbAwU3r",
    // Completion collections (NFT definitions) whose copies carry a "no" field (0.8.2): each
    // copy's picture is drawn at random, whatever character was played, so the claim sheet
    // never says the character is on it. Santa Run's is the first.
    randomPictureCompletions: [
        "7zJXMMgQHH4fm6NYF44L7CU4EkPWYbv9E6LwBNdsR32V"
    ],
    roomProgram: "4TDED2KZZ3tCWF2786uX7hgtUNTfuHpvN3fuav6p1mG2",
    roomState: "9xCKbQxvfDuDo2GX1pB62m11g9ir3EYZGVBkwLYMvyKg",
    collection: "BbxXG4eshE44L9CyyRfvGp9Cf8RucgEMoaNBWgDJk4mb",
    faucetUrl: "https://lez.itsremi.app/faucet/pioneers",
    // Per-platform proving tool downloads; core's config.rs is authoritative for `start("install", "{}")`
    // (including the Linux helper SHA-256 placeholder filled after the CI helper build).
    tools: {
        "darwin-arm64": {
            helperUrl: "https://github.com/jefdiesel/lp0001-nft-gate/releases/download/pioneers-tools-2/pioneers-darwin-arm64",
            helperSha256: "84925078e8d1edb56aae37359ed2b4af912a50e5d4cac1a9147fc4cb2db095ea",
            proverUrl: "https://github.com/risc0/risc0/releases/download/v3.1.0/cargo-risczero-aarch64-apple-darwin.tgz",
            proverSha256: "3b50b0393b8e4158e7129add4cfe0cbc536e994b5abc6a3a435e1e6b841c0990"
        },
        "linux-x86_64": {
            helperUrl: "https://github.com/jefdiesel/lp0001-nft-gate/releases/download/pioneers-tools-2/pioneers-linux-x86_64",
            helperSha256: "",
            proverUrl: "https://github.com/risc0/risc0/releases/download/v3.1.0/cargo-risczero-x86_64-unknown-linux-gnu.tgz",
            proverSha256: "415ca205d4408f5d768b9e4d623f2aac6b869329a6cf965f0c57a88a6dbb5871"
        }
    }
}

export var NETWORKS = {
    testnet04: {
        id: "testnet04",
        label: "Logos LEZ testnet 0.4.1",
        testnet: true,
        zoneId: "52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb",
        channel: "0404040404040404040404040404040404040404040404040404040404040404",
        rpc: "https://testnet.lez.logos.co",
        nftProgram: "DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w",
        gate: DEPLOYED_TESTNET04.gate,
        gateImageId: DEPLOYED_TESTNET04.gateImageId,
        consumer: DEPLOYED_TESTNET04.consumer,
        submissionId: DEPLOYED_TESTNET04.submissionId,
        collection: DEPLOYED_TESTNET04.collection,
        collectionName: DEPLOYED_TESTNET04.collectionName,
        artCid: DEPLOYED_TESTNET04.artCid,
        chunkPrograms: DEPLOYED_TESTNET04.chunkPrograms,
        mintProgram: PIONEERS_TESTNET04.mintProgram,
        mintProgramV2: PIONEERS_TESTNET04.mintProgramV2,
        mintProgramV3: PIONEERS_TESTNET04.mintProgramV3,
        mintProgramV4: PIONEERS_TESTNET04.mintProgramV4,
        mintProgramV5: PIONEERS_TESTNET04.mintProgramV5,
        mintProgramV6: PIONEERS_TESTNET04.mintProgramV6,
        mintSalt: PIONEERS_TESTNET04.mintSalt,
        mintStaging: PIONEERS_TESTNET04.mintStaging,
        randomPictureCompletions: PIONEERS_TESTNET04.randomPictureCompletions,
        roomProgram: PIONEERS_TESTNET04.roomProgram,
        roomState: PIONEERS_TESTNET04.roomState,
        pioneersCollection: PIONEERS_TESTNET04.collection,
        faucetUrl: PIONEERS_TESTNET04.faucetUrl,
        tools: PIONEERS_TESTNET04.tools
    },
    rc3: {
        id: "rc3",
        label: "Logos test network (rc3)",
        testnet: true,
        zoneId: "",
        channel: "",
        rpc: "https://lez.nameswallet.app",
        nftProgram: "CjrUpegdA1RjqDN43T8P19kAkwnD1quAkNkER8k3dw9G",
        gate: "",
        gateImageId: "",
        consumer: "",
        submissionId: "",
        collection: "",
        collectionName: "",
        artCid: "",
        chunkPrograms: [],
        mintProgram: "",
        mintProgramV2: "",
        mintProgramV3: "",
        mintProgramV4: "",
        mintProgramV5: "",
        mintProgramV6: "",
        mintSalt: "",
        mintStaging: "",
        randomPictureCompletions: [],
        roomProgram: "",
        roomState: "",
        pioneersCollection: "",
        faucetUrl: "",
        tools: {
            "darwin-arm64": { helperUrl: "", helperSha256: "", proverUrl: "", proverSha256: "" },
            "linux-x86_64": { helperUrl: "", helperSha256: "", proverUrl: "", proverSha256: "" }
        }
    }
}

var B58_ALPHABET = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
var B58_RE = /^[1-9A-HJ-NP-Za-km-z]{32,44}$/
var HEX32_RE = /^[0-9a-f]{64}$/

/** True when `text` decodes to a 32-byte base58 account or program id (rejects empty and overflow). */
export function isBase58Id(text) {
    if (typeof text !== "string") return false
    var s = text.trim()
    if (!B58_RE.test(s)) return false
    var out = [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
    ]
    for (var i = 0; i < s.length; i++) {
        var carry = B58_ALPHABET.indexOf(s.charAt(i))
        if (carry < 0) return false
        for (var j = 31; j >= 0; j--) {
            carry += out[j] * 58
            out[j] = carry & 255
            carry = Math.floor(carry / 256)
        }
        if (carry !== 0) return false
    }
    return true
}

/** True when `text` is a 32-byte (64-hex) identifier such as a zone_id or channel id. */
export function isHex32(text) {
    if (typeof text !== "string") return false
    var s = text.trim().replace(/^0x/i, "").toLowerCase()
    return HEX32_RE.test(s)
}

function normalizeHex32(val) {
    if (typeof val !== "string") return ""
    var s = val.trim().replace(/^0x/i, "").toLowerCase()
    return HEX32_RE.test(s) ? s : ""
}

function normalizeRpc(url) {
    return String(url || "").trim().toLowerCase().replace(/\/+$/, "")
}

/** Extract the wallet's sequencer RPC URL: prefer `zone.rpc`, fall back to top-level `config.sequencer`. */
export function walletRpc(walletConfig) {
    if (!walletConfig || typeof walletConfig !== "object") return ""
    var zone = walletConfig.zone && typeof walletConfig.zone === "object" ? walletConfig.zone : null
    if (zone && typeof zone.rpc === "string" && zone.rpc.trim() !== "") {
        return zone.rpc.trim()
    }
    if (typeof walletConfig.sequencer === "string" && walletConfig.sequencer.trim() !== "") {
        return walletConfig.sequencer.trim()
    }
    return ""
}

/**
 * Pick the network matching the wallet's `get_config()` reply:
 * 1. Match `zone.zone_id` first (exact 64-hex match against `entry.zoneId`).
 *    If the wallet supplies a `zone_id`, it must never match an entry pinned to a different `zoneId`.
 * 2. Otherwise match `zone.channel` AND sequencer URL (`zone.rpc` or fallback `config.sequencer`).
 * 3. For legacy entries with neither `zoneId` nor `channel` (rc3), match by exact sequencer URL.
 * 4. An unknown zone returns `null` (never falls back to a default).
 */
export function networkFor(walletConfig) {
    if (!walletConfig || typeof walletConfig !== "object") return null
    var zone = walletConfig.zone && typeof walletConfig.zone === "object" ? walletConfig.zone : null
    var zid = zone ? normalizeHex32(zone.zone_id !== undefined && zone.zone_id !== null ? zone.zone_id : zone.zoneId) : ""
    var ch = zone ? normalizeHex32(zone.channel) : ""
    var rpc = normalizeRpc(walletRpc(walletConfig))
    var keys = Object.keys(NETWORKS)

    // 1. Exact zone_id match (preferred; what proof contexts bind).
    if (zid) {
        for (var i = 0; i < keys.length; i++) {
            var byZone = NETWORKS[keys[i]]
            var entryZid = normalizeHex32(byZone.zoneId)
            if (entryZid && entryZid === zid) return byZone
        }
    }

    // 2. Exact channel id + sequencer URL match (for wallets before zone.zone_id is populated).
    if (ch && rpc) {
        for (var j = 0; j < keys.length; j++) {
            var byChRpc = NETWORKS[keys[j]]
            var eZid = normalizeHex32(byChRpc.zoneId)
            if (zid && eZid && eZid !== zid) continue
            var eCh = normalizeHex32(byChRpc.channel)
            var eRpc = normalizeRpc(byChRpc.rpc)
            if (eCh && eRpc && eCh === ch && eRpc === rpc) return byChRpc
        }
    }

    // 3. Legacy RPC-only match for entries with neither zoneId nor channel configured (rc3).
    if (rpc) {
        for (var k = 0; k < keys.length; k++) {
            var byRpc = NETWORKS[keys[k]]
            if (!normalizeHex32(byRpc.zoneId) && !normalizeHex32(byRpc.channel)) {
                var lRpc = normalizeRpc(byRpc.rpc)
                if (lRpc && lRpc === rpc) return byRpc
            }
        }
    }

    return null
}

/** Human-readable label for an unknown wallet zone, for error notices. */
export function describeUnknownZone(walletConfig) {
    if (!walletConfig || typeof walletConfig !== "object") return ""
    var zone = walletConfig.zone && typeof walletConfig.zone === "object" ? walletConfig.zone : null
    if (zone && zone.name && String(zone.name).trim() !== "") return String(zone.name).trim()
    var rpc = walletRpc(walletConfig)
    if (rpc !== "") return rpc
    if (zone && zone.zone_id && String(zone.zone_id).trim() !== "") return String(zone.zone_id).trim().slice(0, 12) + "…"
    if (zone && zone.channel && String(zone.channel).trim() !== "") return String(zone.channel).trim().slice(0, 12) + "…"
    return ""
}

function resolvePlatformTools(netTools, ovTools, platKey) {
    var nt = (netTools && netTools[platKey]) ? netTools[platKey] : {}
    var ot = (ovTools && ovTools[platKey]) ? ovTools[platKey] : {}
    return {
        helperUrl: String(ot.helperUrl !== undefined && String(ot.helperUrl).trim() !== "" ? ot.helperUrl : (nt.helperUrl || "")).trim(),
        helperSha256: String(ot.helperSha256 !== undefined && String(ot.helperSha256).trim() !== "" ? ot.helperSha256 : (nt.helperSha256 || "")).trim(),
        proverUrl: String(ot.proverUrl !== undefined && String(ot.proverUrl).trim() !== "" ? ot.proverUrl : (nt.proverUrl || "")).trim(),
        proverSha256: String(ot.proverSha256 !== undefined && String(ot.proverSha256).trim() !== "" ? ot.proverSha256 : (nt.proverSha256 || "")).trim()
    }
}

/** Combine a per-network entry (or null when unknown) with optional user-entered overrides. */
export function resolveConfig(network, overrides) {
    var ov = overrides || {}
    var hasNet = !!network
    var net = network || {}
    var collection = String(ov.collection !== undefined && String(ov.collection).trim() !== "" ? ov.collection : (net.collection || "")).trim()
    var consumer = String(ov.consumer !== undefined && String(ov.consumer).trim() !== "" ? ov.consumer : (net.consumer || "")).trim()
    var submissionIdRaw = String(ov.submissionId !== undefined && String(ov.submissionId).trim() !== "" ? ov.submissionId : (net.submissionId || "")).trim()
    var submissionId = normalizeHex32(submissionIdRaw)
    var collectionName = String(ov.collectionName !== undefined && String(ov.collectionName).trim() !== "" ? ov.collectionName : (net.collectionName || "")).trim()
    var artCid = String(ov.artCid !== undefined && String(ov.artCid).trim() !== "" ? ov.artCid : (net.artCid || "")).trim()
    var chunkPrograms = []
    if (hasNet && Array.isArray(net.chunkPrograms)) {
        for (var cp = 0; cp < net.chunkPrograms.length; cp++) {
            var prog = String(net.chunkPrograms[cp] || "").trim()
            if (isBase58Id(prog)) chunkPrograms.push(prog)
        }
    }
    var randomPictureCompletions = []
    if (hasNet && Array.isArray(net.randomPictureCompletions)) {
        for (var rp = 0; rp < net.randomPictureCompletions.length; rp++) {
            var def = String(net.randomPictureCompletions[rp] || "").trim()
            if (isBase58Id(def)) randomPictureCompletions.push(def)
        }
    }
    var nftProgram = hasNet ? String(net.nftProgram || "").trim() : ""
    var gate = hasNet ? String(net.gate || "").trim() : ""
    var gateImageId = hasNet ? String(net.gateImageId || "").trim() : ""
    var zoneId = hasNet ? normalizeHex32(net.zoneId) : ""
    var channel = hasNet ? normalizeHex32(net.channel) : ""
    var rpc = hasNet ? String(net.rpc || "").trim() : ""
    var mintProgram = String(ov.mintProgram !== undefined && String(ov.mintProgram).trim() !== "" ? ov.mintProgram : (net.mintProgram || "")).trim()
    var mintProgramV2 = String(ov.mintProgramV2 !== undefined && String(ov.mintProgramV2).trim() !== "" ? ov.mintProgramV2 : (net.mintProgramV2 || "")).trim()
    var mintProgramV3 = String(ov.mintProgramV3 !== undefined && String(ov.mintProgramV3).trim() !== "" ? ov.mintProgramV3 : (net.mintProgramV3 || "")).trim()
    var mintProgramV4 = String(ov.mintProgramV4 !== undefined && String(ov.mintProgramV4).trim() !== "" ? ov.mintProgramV4 : (net.mintProgramV4 || "")).trim()
    var mintProgramV5 = String(ov.mintProgramV5 !== undefined && String(ov.mintProgramV5).trim() !== "" ? ov.mintProgramV5 : (net.mintProgramV5 || "")).trim()
    var mintProgramV6 = String(ov.mintProgramV6 !== undefined && String(ov.mintProgramV6).trim() !== "" ? ov.mintProgramV6 : (net.mintProgramV6 || "")).trim()
    var mintSalt = normalizeHex32(ov.mintSalt !== undefined && String(ov.mintSalt).trim() !== "" ? ov.mintSalt : (net.mintSalt || ""))
    var mintStaging = String(ov.mintStaging !== undefined && String(ov.mintStaging).trim() !== "" ? ov.mintStaging : (net.mintStaging || "")).trim()
    var roomProgram = String(ov.roomProgram !== undefined && String(ov.roomProgram).trim() !== "" ? ov.roomProgram : (net.roomProgram || "")).trim()
    var roomState = String(ov.roomState !== undefined && String(ov.roomState).trim() !== "" ? ov.roomState : (net.roomState || "")).trim()
    var pioneersCollection = String(ov.pioneersCollection !== undefined && String(ov.pioneersCollection).trim() !== "" ? ov.pioneersCollection : (net.pioneersCollection || "")).trim()
    var faucetUrl = String(ov.faucetUrl !== undefined && String(ov.faucetUrl).trim() !== "" ? ov.faucetUrl : (net.faucetUrl || "")).trim()
    var tools = {
        "darwin-arm64": resolvePlatformTools(net.tools, ov.tools, "darwin-arm64"),
        "linux-x86_64": resolvePlatformTools(net.tools, ov.tools, "linux-x86_64")
    }
    var nftProgramValid = hasNet && isBase58Id(nftProgram)
    var gateValid = hasNet && isBase58Id(gate)
    var zoneIdValid = hasNet && isHex32(zoneId)
    var collectionValid = isBase58Id(collection)
    var consumerValid = isBase58Id(consumer)
    var submissionIdValid = isHex32(submissionIdRaw)
    var pioneersDeployed = hasNet && nftProgramValid && gateValid && isBase58Id(mintProgram) && isBase58Id(roomProgram) && isBase58Id(pioneersCollection)
    return {
        known: hasNet,
        networkId: hasNet ? net.id : "unknown",
        networkLabel: hasNet ? net.label : "Network not set up",
        testnet: hasNet && net.testnet === true,
        zoneId: zoneId,
        zoneIdValid: zoneIdValid,
        channel: channel,
        rpc: rpc,
        nftProgram: nftProgram,
        nftProgramValid: nftProgramValid,
        gate: gate,
        gateValid: gateValid,
        gateImageId: gateImageId,
        consumer: consumer,
        submissionId: submissionId,
        collection: collection,
        collectionName: collectionName,
        artCid: artCid,
        chunkPrograms: chunkPrograms,
        mintProgram: mintProgram,
        mintProgramV2: isBase58Id(mintProgramV2) ? mintProgramV2 : "",
        mintProgramV3: isBase58Id(mintProgramV3) ? mintProgramV3 : "",
        mintProgramV4: isBase58Id(mintProgramV4) ? mintProgramV4 : "",
        mintProgramV5: isBase58Id(mintProgramV5) ? mintProgramV5 : "",
        mintProgramV6: isBase58Id(mintProgramV6) ? mintProgramV6 : "",
        mintSalt: mintSalt,
        mintStaging: mintStaging,
        randomPictureCompletions: randomPictureCompletions,
        roomProgram: roomProgram,
        roomState: roomState,
        pioneersCollection: pioneersCollection,
        faucetUrl: faucetUrl,
        tools: tools,
        pioneersDeployed: pioneersDeployed,
        collectionValid: collectionValid,
        consumerValid: consumerValid,
        submissionIdValid: submissionIdValid,
        readyOffchain: hasNet && nftProgramValid && collectionValid,
        readyOnchain: hasNet && nftProgramValid && collectionValid && consumerValid && submissionIdValid,
        canVerifyOffchain: hasNet && rpc !== "" && zoneIdValid && gateValid && nftProgramValid && collectionValid
    }
}
