// SPDX-License-Identifier: MIT OR Apache-2.0
use super::*;

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("pieces-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn state(v: &Value) -> &str {
    assert_eq!(v["ok"], false);
    assert!(!v["error"].as_str().unwrap().is_empty());
    v["state"].as_str().unwrap()
}

#[test]
fn a_piece_is_made_larger_by_whole_pixels_and_reads_back_the_same() {
    let kit = parts::Kit::read(include_bytes!("testdata/parts-v1.png")).unwrap();
    let small = kit.draw(0).unwrap();
    let png = png_of(kit.width, kit.height, &small).unwrap();
    let (mime, w, h, big) = art::decode_image_rgba(&png).unwrap();
    let by = w / kit.width;
    assert_eq!((mime, w, h), ("image/png", kit.width * by, kit.height * by));
    assert!(w.max(h) <= SIDE && w.max(h) + by > SIDE);
    for y in 0..h {
        for x in 0..w {
            let at = ((y * w + x) * 4) as usize;
            let from = ((y / by * kit.width + x / by) * 4) as usize;
            assert_eq!(big[at..at + 4], small[from..from + 4]);
        }
    }
}

#[test]
fn pixel_art_stays_small_enough_to_hand_to_another_app() {
    // 40 a side and every pixel another colour: more than any drawn piece has.
    let noise: Vec<u8> = (0..1_600_u32)
        .flat_map(|i| {
            let n = i.wrapping_mul(2_654_435_761);
            [(n >> 24) as u8, (n >> 16) as u8, (n >> 8) as u8, 255]
        })
        .collect();
    let png = png_of(40, 40, &noise).unwrap();
    assert!(png.len() < 100 * 1024, "{}", png.len());
}

#[test]
fn a_large_picture_is_made_smaller() {
    let (w, h, px) = sized(2_048, 1_000, &vec![9; 2_048 * 1_000 * 4]);
    assert_eq!((w, h), (1_024, 500));
    assert_eq!(px.len(), 1_024 * 500 * 4);
}

#[test]
fn a_row_is_digits_only() {
    assert_eq!(row_of("0").unwrap(), 0);
    assert_eq!(row_of(" 939 ").unwrap(), 939);
    for bad in [
        "",
        " ",
        "-1",
        "+1",
        "1.0",
        "1e3",
        "0x1",
        "99999999999",
        "1 2",
        "٣",
        "1;ls",
        "null",
    ] {
        assert_eq!(row_of(bad).unwrap_err().0, "bad_request", "{bad}");
    }
}

#[test]
fn a_bad_request_never_reaches_the_chain() {
    let dir = temp("bad");
    // No address to call: a call would answer otherwise.
    let cfg = NetworkConfig::default();
    let mut cache = ArtCache::default();
    for config in ["", "../../etc/passwd", "0OIl", "a\0b", &"9".repeat(5_000)] {
        let v = piece_png(&dir, &cfg, &mut cache, config, "0");
        assert!(matches!(state(&v), "bad_request" | "failed"), "{v}");
    }
    assert_eq!(
        state(&piece_save(&dir, &cfg, &mut cache, "x", "-1")),
        "bad_request"
    );
}

#[test]
fn a_file_is_never_replaced() {
    let home = temp("save");
    let first = save(&home, "Skulls #904", b"one").unwrap();
    assert_eq!(first["file"], "Skulls-904.png");
    assert_eq!(save(&home, "Skulls #904", b"one").unwrap(), first);
    let second = save(&home, "Skulls #904", b"two").unwrap();
    assert_eq!(second["file"], "Skulls-904-2.png");
    let down = home.join("Downloads");
    assert_eq!(std::fs::read(down.join("Skulls-904.png")).unwrap(), b"one");
    assert_eq!(
        std::fs::read(down.join("Skulls-904-2.png")).unwrap(),
        b"two"
    );
    assert_eq!(
        second["path"],
        *down.join("Skulls-904-2.png").to_string_lossy()
    );
}

#[cfg(unix)]
#[test]
fn a_link_is_not_followed_and_a_closed_folder_is_said() {
    use std::os::unix::fs::PermissionsExt as _;
    let home = temp("link");
    let down = home.join("Downloads");
    std::fs::create_dir_all(&down).unwrap();
    std::os::unix::fs::symlink(home.join("target"), down.join("a.png")).unwrap();
    assert_eq!(save(&home, "a", b"x").unwrap()["file"], "a-2.png");
    assert!(!home.join("target").exists());
    std::fs::set_permissions(&down, std::fs::Permissions::from_mode(0o500)).unwrap();
    let e = save(&home, "b", b"x");
    std::fs::set_permissions(&down, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(e.unwrap_err(), no("refused", NOT_ALLOWED));
}

#[test]
fn a_name_from_the_chain_stays_one_plain_file_name() {
    for (name, want) in [
        ("../../.ssh/authorized_keys", "ssh-authorized-keys"),
        ("/etc/passwd", "etc-passwd"),
        ("..", "piece"),
        ("", "piece"),
        ("a\0b\nc", "a-b-c"),
        ("-rf ~", "rf"),
        ("$(id)`id`", "id-id"),
        ("Čert č. 7", "Čert-č-7"),
    ] {
        assert_eq!(file_stem(name), want);
    }
    assert!(file_stem(&"🦴名".repeat(400)).len() <= 200);
}

#[test]
fn only_xs_page_is_opened_whatever_the_text_says() {
    for text in [
        "I got Skulls #940 of 1,111, on Logos. https://nameswallet.app/skulls/",
        "&url=https://evil.example#x",
        "\"; open /Applications/Calculator.app; \"",
        "$(id) `id` | ls > x",
        "--args -a Terminal",
        "%0a%00 ../..",
        "ünï 🦴",
    ] {
        let a = x_address(text).unwrap();
        let rest = a.strip_prefix(X_POST).unwrap();
        assert!(rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~%".contains(&b)));
        let mut back = Vec::new();
        let mut bytes = rest.bytes();
        while let Some(b) = bytes.next() {
            back.push(if b == b'%' {
                let two = [bytes.next().unwrap(), bytes.next().unwrap()];
                u8::from_str_radix(std::str::from_utf8(&two).unwrap(), 16).unwrap()
            } else {
                b
            });
        }
        assert_eq!(back, text.as_bytes());
    }
    for bad in [
        "",
        "  ",
        "a\nb",
        "a\0b",
        "a\u{7f}",
        "a\u{85}b",
        &"é".repeat(401),
    ] {
        assert_eq!(x_address(bad).unwrap_err().0, "bad_request");
    }
    assert!(x_address(&"é".repeat(400)).is_ok());
}

#[test]
fn x_opens_once_in_three_seconds_and_a_bad_text_doesnt_count() {
    let last = Mutex::new(None);
    let opened = Mutex::new(0);
    let share = |text: &str| {
        share_with(text, &last, |_| {
            *opened.lock().unwrap() += 1;
            Ok(())
        })
    };
    assert_eq!(state(&share("a\nb")), "bad_request");
    assert_eq!(share("hello"), json!({ "ok": true }));
    assert_eq!(state(&share("again")), "busy");
    *last.lock().unwrap() = Instant::now().checked_sub(BETWEEN_SHARES);
    assert_eq!(share("later"), json!({ "ok": true }));
    assert_eq!(*opened.lock().unwrap(), 2);
}

#[cfg(unix)]
#[test]
fn an_opener_that_fails_or_isnt_there_is_said() {
    assert!(open("/usr/bin/true", "x").is_ok());
    assert_eq!(open("/usr/bin/false", "x").unwrap_err().1, NO_BROWSER);
    assert_eq!(open("/nonexistent/open", "x").unwrap_err().1, NO_BROWSER);
}
