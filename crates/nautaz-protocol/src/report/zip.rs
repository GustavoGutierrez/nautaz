//! Spec 044-A: minimal stored (uncompressed) ZIP writer for the report package.
//!
//! Entries are written in the given order with a fixed DOS time (1980-01-01), so the same
//! input always gives the same bytes. Names are verified: flat or relative, `/` separated,
//! no `..`, no absolute paths, no drive letters, no empty components, a small ASCII set.
//! ZIP64 is not needed (the report is bounded far below 4 GiB).

use super::super::*;

fn zip_error(message: impl Into<String>) -> CommandError {
    CommandError::new("REPORT_EXPORT_FAILED", message.into())
}

/// Verify one entry name (see the module docs).
pub fn validate_zip_entry_name(name: &str) -> Result<(), CommandError> {
    let bad = || Err(zip_error(format!("invalid report entry name {name:?}")));
    if name.is_empty() || name.len() > 200 || name.starts_with('/') || name.ends_with('/') {
        return bad();
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/'))
    {
        return bad();
    }
    if name
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return bad();
    }
    Ok(())
}

/// Write a stored ZIP with `entries` in order.
pub fn write_stored_zip(entries: &[(String, Vec<u8>)]) -> Result<Vec<u8>, CommandError> {
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    let mut central = Vec::new();
    // 1980-01-01 00:00:00 in DOS format.
    let (dos_time, dos_date) = (0u16, (1u16 << 5) | 1);
    for (name, data) in entries {
        validate_zip_entry_name(name)?;
        if !seen.insert(name.as_str()) {
            return Err(zip_error(format!("duplicate report entry {name:?}")));
        }
        let size = u32::try_from(data.len()).map_err(|_| zip_error("entry too large"))?;
        let offset = u32::try_from(out.len()).map_err(|_| zip_error("package too large"))?;
        let crc = crc32fast::hash(data);
        let name_len = name.len() as u16;
        // Local file header.
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 names
        out.extend_from_slice(&0u16.to_le_bytes()); // stored
        out.extend_from_slice(&dos_time.to_le_bytes());
        out.extend_from_slice(&dos_date.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        // Central directory record.
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&0x031Eu16.to_le_bytes()); // made by: Unix, 3.0
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0x0800u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&dos_time.to_le_bytes());
        central.extend_from_slice(&dos_date.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra
        central.extend_from_slice(&0u16.to_le_bytes()); // comment
        central.extend_from_slice(&0u16.to_le_bytes()); // disk
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        // Regular file, 0644.
        central.extend_from_slice(&((0o100_644u32) << 16).to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let cd_offset = u32::try_from(out.len()).map_err(|_| zip_error("package too large"))?;
    let count = u16::try_from(entries.len()).map_err(|_| zip_error("too many entries"))?;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    Ok(out)
}

/// Entry names of a ZIP written by [`write_stored_zip`], from its central directory.
pub fn zip_entry_names(zip: &[u8]) -> Result<Vec<String>, CommandError> {
    let read16 = |i: usize| zip.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let read32 = |i: usize| {
        zip.get(i..i + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let eocd = zip
        .len()
        .checked_sub(22)
        .ok_or_else(|| zip_error("not a zip"))?;
    if read32(eocd) != Some(0x0605_4b50) {
        return Err(zip_error("not a zip"));
    }
    let count = read16(eocd + 10).unwrap_or(0) as usize;
    let mut at = read32(eocd + 16).unwrap_or(0) as usize;
    let mut names = Vec::new();
    for _ in 0..count {
        if read32(at) != Some(0x0201_4b50) {
            return Err(zip_error("bad central directory"));
        }
        let len = read16(at + 28).unwrap_or(0) as usize;
        let extra = read16(at + 30).unwrap_or(0) as usize;
        let comment = read16(at + 32).unwrap_or(0) as usize;
        let name = zip
            .get(at + 46..at + 46 + len)
            .ok_or_else(|| zip_error("truncated"))?;
        names.push(String::from_utf8_lossy(name).into_owned());
        at += 46 + len + extra + comment;
    }
    Ok(names)
}

#[cfg(test)]
#[path = "zip_tests.rs"]
mod tests;
