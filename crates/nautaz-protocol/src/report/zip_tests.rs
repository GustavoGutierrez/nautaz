use super::*;

fn u16_at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}
fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

#[test]
fn e01_zip_entry_names_are_flat_or_relative_and_verified() {
    for ok in ["index.html", "ctrf-report.json", "data/frame-000003.png"] {
        validate_zip_entry_name(ok).unwrap();
    }
    for bad in [
        "",
        "/abs.png",
        "../x",
        "data/../x",
        "a\\b",
        "C:/x",
        "data//x",
        "./x",
        "data/",
        "a\0b",
        "data/a b.png",
    ] {
        assert_eq!(
            validate_zip_entry_name(bad).unwrap_err().code,
            "REPORT_EXPORT_FAILED",
            "{bad:?}"
        );
    }
}

#[test]
fn e01_stored_zip_layout_crc_and_determinism() {
    let entries = vec![
        ("index.html".to_string(), b"<p>hi</p>".to_vec()),
        ("data/a.png".to_string(), b"123456789".to_vec()),
    ];
    let zip = write_stored_zip(&entries).unwrap();
    assert_eq!(zip, write_stored_zip(&entries).unwrap());
    // Local header of the first entry.
    assert_eq!(u32_at(&zip, 0), 0x0403_4b50);
    assert_eq!(u16_at(&zip, 8), 0, "stored (no compression)");
    // CRC-32 check value of "123456789" in the second entry.
    let second = 30 + "index.html".len() + 9;
    assert_eq!(u32_at(&zip, second), 0x0403_4b50);
    assert_eq!(u32_at(&zip, second + 14), 0xCBF4_3926);
    // End of central directory: two entries.
    let eocd = zip.len() - 22;
    assert_eq!(u32_at(&zip, eocd), 0x0605_4b50);
    assert_eq!(u16_at(&zip, eocd + 10), 2);
    assert_eq!(
        zip_entry_names(&zip).unwrap(),
        vec!["index.html", "data/a.png"]
    );
}

#[test]
fn e01_zip_rejects_duplicates_and_bad_names() {
    let dup = vec![("a".to_string(), vec![]), ("a".to_string(), vec![])];
    assert_eq!(
        write_stored_zip(&dup).unwrap_err().code,
        "REPORT_EXPORT_FAILED"
    );
    let bad = vec![("../a".to_string(), vec![])];
    assert!(write_stored_zip(&bad).is_err());
}
