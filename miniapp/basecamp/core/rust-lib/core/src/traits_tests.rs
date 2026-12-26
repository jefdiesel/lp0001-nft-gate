// SPDX-License-Identifier: MIT OR Apache-2.0
//! A Completion copy's optional traits (0.8.2): scene, hat, outfit and the picture number, in
//! the referee's note and in its list of printed copies. All data here is made up.

use super::*;
use serde_json::json;

fn id(n: u8) -> String {
    bs58::encode([n; 32]).into_string()
}

fn cid(n: u8) -> String {
    format!("cid://{}", crate::art::encode_cid(&[n; 32]))
}

fn note(extra: Value) -> Vec<u8> {
    let mut n = json!({ "v": 1, "game": "santarun", "character": "Cool Santa", "picture": cid(7),
        "score": 9970, "time_ms": 512250, "lives": 9, "lives_lost": 0, "replay": cid(8) });
    for (k, v) in extra.as_object().unwrap() {
        n[k] = v.clone();
    }
    serde_json::to_vec(&n).unwrap()
}

fn traits_of(bytes: &[u8]) -> Vec<(&'static str, String)> {
    parse_completion_note(bytes).expect("the note reads").traits
}

#[test]
fn a_note_gives_its_traits_in_order() {
    let n = parse_completion_note(&note(json!({ "no": 42, "outfit": "Pink", "hat": "Red",
        "scene": "Santa's Workshop" })))
    .unwrap();
    let want: Vec<(&str, String)> = vec![
        ("scene", "Santa's Workshop".to_owned()),
        ("hat", "Red".to_owned()),
        ("outfit", "Pink".to_owned()),
        ("no", "42".to_owned()),
    ];
    assert_eq!(n.traits, want);
    let v = n.view();
    assert_eq!(v["scene"], "Santa's Workshop");
    assert_eq!(
        (v["hat"].as_str(), v["outfit"].as_str(), v["no"].as_str()),
        (Some("Red"), Some("Pink"), Some("42"))
    );
    assert_eq!(v["character"], "Cool Santa");
}

#[test]
fn a_note_made_before_traits_shows_none() {
    let n = parse_completion_note(&note(json!({}))).unwrap();
    assert!(n.traits.is_empty());
    let v = n.view();
    for (key, _) in NOTE_TRAITS {
        assert!(v.get(*key).is_none(), "{key}");
    }
}

#[test]
fn hostile_traits_are_cleaned_cut_or_left_out_alone() {
    // Control and direction characters go; the apostrophe, quotes and markup stay plain text.
    let t = traits_of(&note(
        json!({ "scene": "Ice\u{202E} Cave\u{7}\n", "hat": "<b>Gold</b> \"x\" \\ 'y'" }),
    ));
    assert_eq!(t[0], ("scene", "Ice Cave".to_owned()));
    assert_eq!(t[1], ("hat", "<b>Gold</b> \"x\" \\ 'y'".to_owned()));
    // Longer than 48 characters: cut at 48 (characters, not bytes).
    let long = "é".repeat(200);
    let t = traits_of(&note(json!({ "scene": long })));
    assert_eq!(t[0].1.chars().count(), NOTE_MAX_TRAIT_CHARS);
    // Not text, empty, or only control and direction characters: that trait alone is left out.
    for bad in [
        json!(7),
        json!(["Ice Cave"]),
        json!({ "a": 1 }),
        json!(null),
        json!(true),
        json!(""),
        json!("   "),
        json!("\u{202E}\u{200F}\u{7}"),
    ] {
        let n = parse_completion_note(&note(json!({ "scene": bad.clone(), "hat": "Red" })))
            .unwrap_or_else(|| panic!("the note still reads with scene {bad}"));
        assert_eq!(n.traits, vec![("hat", "Red".to_owned())], "scene {bad}");
        assert!(n.view().get("scene").is_none());
    }
    // The picture number: a whole number from 1 to 100,000 only.
    for (v, want) in [
        (json!(1), Some("1")),
        (json!(1111), Some("1111")),
        (json!(100_000), Some("100000")),
    ] {
        let t = traits_of(&note(json!({ "no": v })));
        assert_eq!(t.first().map(|(_, s)| s.as_str()), want);
    }
    for bad in [
        json!(0),
        json!(-1),
        json!(100_001),
        json!(1.5),
        json!("42"),
        json!(true),
        json!(u64::MAX),
    ] {
        assert!(
            traits_of(&note(json!({ "no": bad.clone() }))).is_empty(),
            "no {bad}"
        );
    }
    // Unknown fields stay ignored.
    assert!(traits_of(&note(json!({ "hair": "Long", "Scene": "Up" }))).is_empty());
}

#[test]
fn three_long_traits_and_a_number_fit_in_a_note() {
    // The mint keeps at most 1,024 bytes of note; the longest traits (48 four-byte characters
    // each) still leave room.
    let wide = "😀".repeat(NOTE_MAX_TRAIT_CHARS);
    let bytes = note(json!({ "scene": wide, "hat": wide, "outfit": wide, "no": 100_000 }));
    assert!(bytes.len() <= MAX_COPY_NOTE_BYTES, "{} bytes", bytes.len());
    assert_eq!(traits_of(&bytes).len(), 4);
}

fn list(copies: Vec<Value>) -> Value {
    json!({ "version": 1, "game": "dfb2ccd1339fafc10196520a6a6b31a4", "nft": "completion",
        "collection": id(3), "printed": copies.len(), "copies": copies })
}

fn copy(n: u8, extra: Value) -> Value {
    let mut c = json!({ "number": n, "holding": id(0x40 + n), "character": "Elf", "picture": cid(0x50 + n),
        "score": 9000 + u64::from(n), "time_ms": 500_000, "lives_lost": 0 });
    for (k, v) in extra.as_object().unwrap() {
        c[k] = v.clone();
    }
    c
}

#[test]
fn the_copies_list_carries_traits_with_and_without() {
    let body = list(vec![
        copy(
            1,
            json!({ "scene": "Northern Lights", "hat": "Gold", "outfit": "Blue", "no": 7 }),
        ),
        copy(2, json!({})),
        copy(3, json!({ "scene": "x".repeat(300), "hat": 5, "no": "9" })),
    ]);
    let got = crate::finisher::parse_copies(&body, "dfb2ccd1339fafc10196520a6a6b31a4").unwrap();
    assert_eq!(got.copies.len(), 3, "a bad trait never drops a copy");
    assert_eq!(got.dropped, 0);
    let v: Vec<Value> = got.copies.iter().map(|c| c.view()).collect();
    assert_eq!(
        (
            v[0]["scene"].as_str(),
            v[0]["hat"].as_str(),
            v[0]["outfit"].as_str(),
            v[0]["no"].as_str()
        ),
        (
            Some("Northern Lights"),
            Some("Gold"),
            Some("Blue"),
            Some("7")
        )
    );
    for key in ["scene", "hat", "outfit", "no"] {
        assert!(v[1].get(key).is_none(), "copy 2 {key}");
    }
    assert_eq!(v[2]["scene"].as_str().unwrap().len(), NOTE_MAX_TRAIT_CHARS);
    assert!(v[2].get("hat").is_none() && v[2].get("no").is_none());
}
