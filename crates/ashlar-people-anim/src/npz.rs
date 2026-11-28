//! A reader for the `.npz` archives a motion model writes.
//!
//! An `.npz` is a zip archive of `.npy` arrays. This reads the arrays a take holds,
//! stored or deflated, little-endian, with bounds-checked sizes so malformed archives
//! fail cleanly instead of panicking or exhausting memory.

use std::collections::BTreeMap;
use std::io::Read;

/// Maximum decompressed byte length accepted for a single `.npy` entry (128 MiB).
const MAX_ENTRY_BYTES: usize = 128 * 1024 * 1024;
/// Maximum number of entries accepted in a single `.npz` archive.
const MAX_ENTRIES: usize = 1024;

/// Why an archive could not be read.
#[derive(Debug, thiserror::Error)]
pub enum NpzError {
    /// The bytes are not a zip archive this reader understands.
    #[error("not a readable zip archive: {0}")]
    Zip(&'static str),
    /// An entry is not a `.npy` array this reader understands.
    #[error("array `{name}`: {reason}")]
    Array {
        /// Name of the array in the archive.
        name: String,
        /// What was wrong with it.
        reason: String,
    },
    /// The archive has no array of this name.
    #[error("the archive has no array `{0}`")]
    Missing(String),
}

/// One array: its shape and its values as `f32`.
///
/// Booleans read as 0 and 1 and integers as their value, which is all a take needs.
#[derive(Clone, Debug, PartialEq)]
pub struct Array {
    /// Length of each axis.
    pub shape: Vec<usize>,
    /// Values in row-major order.
    pub values: Vec<f32>,
}

/// The arrays of an archive, by name without the `.npy` suffix.
///
/// # Errors
/// Returns [`NpzError`] if the zip framing or any `.npy` array is malformed or exceeds bounds.
pub fn read(bytes: &[u8]) -> Result<BTreeMap<String, Array>, NpzError> {
    let mut arrays = BTreeMap::new();
    for entry in entries(bytes)? {
        let name = entry.name.trim_end_matches(".npy").to_owned();
        // A string array, such as the prompt, is not numeric; it is skipped.
        if let Some(array) = parse_npy(&name, &entry.data)? {
            arrays.insert(name, array);
        }
    }
    Ok(arrays)
}

struct Entry {
    name: String,
    data: Vec<u8>,
}

fn u16_at(bytes: &[u8], at: usize) -> Option<usize> {
    let end = at.checked_add(2)?;
    Some(usize::from(u16::from_le_bytes(
        bytes.get(at..end)?.try_into().ok()?,
    )))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<usize> {
    let end = at.checked_add(4)?;
    usize::try_from(u32::from_le_bytes(bytes.get(at..end)?.try_into().ok()?)).ok()
}

/// Walks the central directory, which is where a zip records each entry's true sizes.
fn entries(bytes: &[u8]) -> Result<Vec<Entry>, NpzError> {
    const END: &[u8] = b"PK\x05\x06";
    const CENTRAL: &[u8] = b"PK\x01\x02";
    const LOCAL: &[u8] = b"PK\x03\x04";
    let end = bytes
        .windows(4)
        .rposition(|window| window == END)
        .ok_or(NpzError::Zip("no end of central directory"))?;
    let count = u16_at(bytes, end.checked_add(10).ok_or(NpzError::Zip("overflow"))?)
        .ok_or(NpzError::Zip("truncated end record"))?;
    if count > MAX_ENTRIES {
        return Err(NpzError::Zip("too many archive entries"));
    }
    let mut at = u32_at(bytes, end.checked_add(16).ok_or(NpzError::Zip("overflow"))?)
        .ok_or(NpzError::Zip("truncated end record"))?;
    let mut found = Vec::with_capacity(count);
    for _ in 0..count {
        let header_end = at.checked_add(46).ok_or(NpzError::Zip("offset overflow"))?;
        let header = bytes
            .get(at..header_end)
            .filter(|header| header.starts_with(CENTRAL))
            .ok_or(NpzError::Zip("bad central directory entry"))?;
        let method = u16_at(header, 10).ok_or(NpzError::Zip("truncated entry"))?;
        let packed = u32_at(header, 20).ok_or(NpzError::Zip("truncated entry"))?;
        let size = u32_at(header, 24).ok_or(NpzError::Zip("truncated entry"))?;
        let name_len = u16_at(header, 28).ok_or(NpzError::Zip("truncated entry"))?;
        let extra_len = u16_at(header, 30).ok_or(NpzError::Zip("truncated entry"))?;
        let comment_len = u16_at(header, 32).ok_or(NpzError::Zip("truncated entry"))?;
        let local = u32_at(header, 42).ok_or(NpzError::Zip("truncated entry"))?;
        if packed == 0xffff_ffff || size == 0xffff_ffff {
            return Err(NpzError::Zip("zip64 archives are not supported"));
        }
        if size > MAX_ENTRY_BYTES {
            return Err(NpzError::Zip("entry exceeds maximum allowed size"));
        }
        let name_end = header_end
            .checked_add(name_len)
            .ok_or(NpzError::Zip("name length overflow"))?;
        let name = bytes
            .get(header_end..name_end)
            .map(|name| String::from_utf8_lossy(name).into_owned())
            .ok_or(NpzError::Zip("truncated entry name"))?;
        let local_end = local
            .checked_add(30)
            .ok_or(NpzError::Zip("local header overflow"))?;
        let local_header = bytes
            .get(local..local_end)
            .filter(|header| header.starts_with(LOCAL))
            .ok_or(NpzError::Zip("bad local header"))?;
        let local_name_len =
            u16_at(local_header, 26).ok_or(NpzError::Zip("truncated local header"))?;
        let local_extra_len =
            u16_at(local_header, 28).ok_or(NpzError::Zip("truncated local header"))?;
        let start = local_end
            .checked_add(local_name_len)
            .and_then(|v| v.checked_add(local_extra_len))
            .ok_or(NpzError::Zip("data offset overflow"))?;
        let raw_end = start
            .checked_add(packed)
            .ok_or(NpzError::Zip("entry length overflow"))?;
        let raw = bytes
            .get(start..raw_end)
            .ok_or(NpzError::Zip("entry runs past the end of the archive"))?;
        let data = match method {
            0 => {
                if raw.len() > MAX_ENTRY_BYTES {
                    return Err(NpzError::Zip("stored entry exceeds maximum allowed size"));
                }
                raw.to_vec()
            }
            8 => {
                let mut data = Vec::with_capacity(size.min(4 * 1024 * 1024));
                let mut limited = flate2::read::DeflateDecoder::new(raw)
                    .take((MAX_ENTRY_BYTES as u64).saturating_add(1));
                limited
                    .read_to_end(&mut data)
                    .map_err(|_| NpzError::Zip("an entry does not inflate"))?;
                if data.len() > MAX_ENTRY_BYTES {
                    return Err(NpzError::Zip("inflated entry exceeds maximum allowed size"));
                }
                data
            }
            _ => return Err(NpzError::Zip("an entry uses an unknown compression method")),
        };
        found.push(Entry { name, data });
        at = name_end
            .checked_add(extra_len)
            .and_then(|v| v.checked_add(comment_len))
            .ok_or(NpzError::Zip("central directory stride overflow"))?;
    }
    Ok(found)
}

/// Parses one `.npy` array, or returns `None` for a type that is not a number.
fn parse_npy(name: &str, data: &[u8]) -> Result<Option<Array>, NpzError> {
    let bad = |reason: &str| NpzError::Array {
        name: name.to_owned(),
        reason: reason.to_owned(),
    };
    if !data.starts_with(b"\x93NUMPY") {
        return Err(bad("not a .npy array"));
    }
    let major = *data.get(6).ok_or_else(|| bad("truncated"))?;
    let (header_len, header_at) = if major == 1 {
        (u16_at(data, 8).ok_or_else(|| bad("truncated"))?, 10usize)
    } else if major == 2 || major == 3 {
        (u32_at(data, 8).ok_or_else(|| bad("truncated"))?, 12usize)
    } else {
        return Err(bad("unsupported .npy version"));
    };
    let header_end = header_at
        .checked_add(header_len)
        .ok_or_else(|| bad("header length overflow"))?;
    let header = data
        .get(header_at..header_end)
        .map(String::from_utf8_lossy)
        .ok_or_else(|| bad("truncated header"))?;
    let body = &data[header_end..];

    let field = |key: &str| {
        let at = header.find(key)? + key.len();
        Some(header[at..].trim_start_matches([':', ' ']).to_owned())
    };
    let descr = field("'descr'").ok_or_else(|| bad("no dtype"))?;
    let descr = descr
        .trim_start_matches('\'')
        .split('\'')
        .next()
        .unwrap_or_default()
        .to_owned();
    if field("'fortran_order'").is_some_and(|value| value.starts_with("True")) {
        return Err(bad("column-major arrays are not supported"));
    }
    let shape_text = field("'shape'").ok_or_else(|| bad("no shape"))?;
    let mut shape = Vec::new();
    let tuple = shape_text
        .trim_start_matches('(')
        .split(')')
        .next()
        .unwrap_or_default();
    for raw_axis in tuple.split(',') {
        let trimmed = raw_axis.trim();
        if trimmed.is_empty() {
            continue;
        }
        let dim = trimmed
            .parse::<usize>()
            .map_err(|_| bad("invalid shape axis"))?;
        shape.push(dim);
    }
    let count = shape
        .iter()
        .try_fold(1usize, |acc, &dim| acc.checked_mul(dim))
        .ok_or_else(|| bad("shape element count overflow"))?;

    let (width, read): (usize, fn(&[u8]) -> f32) = match descr.as_str() {
        "<f4" => (4, |b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
        "<f8" => (8, |b| {
            f64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]) as f32
        }),
        "<i8" => (8, |b| {
            i64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]) as f32
        }),
        "<i4" => (4, |b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32),
        "|b1" | "|u1" => (1, |b| f32::from(b[0])),
        _ => return Ok(None),
    };
    let expected_bytes = count
        .checked_mul(width)
        .ok_or_else(|| bad("array byte length overflow"))?;
    if body.len() < expected_bytes {
        return Err(bad("fewer values than its shape says"));
    }
    let values = body.chunks_exact(width).take(count).map(read).collect();
    Ok(Some(Array { shape, values }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stored zip of one `.npy` array, built by hand.
    fn archive(name: &str, npy: &[u8]) -> Vec<u8> {
        let size = u32::try_from(npy.len()).expect("small").to_le_bytes();
        let name_len = u16::try_from(name.len()).expect("small").to_le_bytes();
        let mut zip = Vec::new();
        zip.extend(b"PK\x03\x04");
        zip.extend([20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        zip.extend([0; 4]);
        zip.extend(size);
        zip.extend(size);
        zip.extend(name_len);
        zip.extend([0, 0]);
        zip.extend(name.as_bytes());
        zip.extend(npy);
        let central = u32::try_from(zip.len()).expect("small").to_le_bytes();
        zip.extend(b"PK\x01\x02");
        zip.extend([20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        zip.extend([0; 4]);
        zip.extend(size);
        zip.extend(size);
        zip.extend(name_len);
        zip.extend([0; 12]);
        zip.extend([0; 4]);
        zip.extend(name.as_bytes());
        let central_len = u32::try_from(46 + name.len()).expect("small").to_le_bytes();
        zip.extend(b"PK\x05\x06");
        zip.extend([0, 0, 0, 0, 1, 0, 1, 0]);
        zip.extend(central_len);
        zip.extend(central);
        zip.extend([0, 0]);
        zip
    }

    fn npy(descr: &str, shape: &str, body: &[u8]) -> Vec<u8> {
        let mut header =
            format!("{{'descr': '{descr}', 'fortran_order': False, 'shape': {shape}, }}");
        while (10 + header.len() + 1) % 16 != 0 {
            header.push(' ');
        }
        header.push('\n');
        let mut out = b"\x93NUMPY\x01\x00".to_vec();
        out.extend(u16::try_from(header.len()).expect("small").to_le_bytes());
        out.extend(header.as_bytes());
        out.extend(body);
        out
    }

    #[test]
    fn a_float_array_reads_with_its_shape() {
        let body: Vec<u8> = [1.0_f32, 2.0, 3.0, 4.0, 5.0, 6.0]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let arrays = read(&archive("joints.npy", &npy("<f4", "(2, 3)", &body))).expect("reads");
        let joints = &arrays["joints"];
        assert_eq!(joints.shape, [2, 3]);
        assert_eq!(joints.values, [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    }

    #[test]
    fn booleans_and_scalars_read_as_numbers_and_text_is_skipped() {
        let contacts = read(&archive("c.npy", &npy("|b1", "(3,)", &[1, 0, 1]))).expect("reads");
        assert_eq!(contacts["c"].values, [1.0, 0.0, 1.0]);
        let fps = read(&archive(
            "fps.npy",
            &npy("<i8", "()", &20_i64.to_le_bytes()),
        ))
        .expect("reads");
        assert_eq!(fps["fps"].shape, Vec::<usize>::new());
        assert_eq!(fps["fps"].values, [20.0]);
        let text = read(&archive("text.npy", &npy("<U4", "()", &[0; 16]))).expect("reads");
        assert!(text.is_empty());
    }

    #[test]
    fn bytes_that_are_not_a_zip_are_refused() {
        assert!(matches!(read(b"not a zip"), Err(NpzError::Zip(_))));
    }

    #[test]
    fn overflowing_shape_is_refused_without_panic() {
        let bad_npy = npy("<f4", "(10000000000, 10000000000)", &[]);
        assert!(matches!(
            read(&archive("huge.npy", &bad_npy)),
            Err(NpzError::Array { .. })
        ));
    }
}
