// SPDX-License-Identifier: GPL-3.0-only
//! Pure-Rust `.sb3` archive reader/writer and initial asset priority planner.
//!
//! Ported from `web/fast-sb3.js` and `web/early-preload.js` (`collectPrioritizedMd5s`).
//! Uses `flate2` directly (raw DEFLATE method 8 + Stored method 0 + CRC32 via `flate2::Crc`)
//! so both `wasm32-unknown-unknown` and native builds work with zero extra dependencies.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::io::{Read, Write};

use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::{Compression, Crc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::project_guard::{
    ProjectLimits, ProjectRejected, guard_asset_total, guard_duplicate_entries, guard_entry,
    guard_project_json, guard_project_json_bytes, guard_sprite_json, guard_svg_upload,
};

// ZIP format signatures (PKWARE APPNOTE / web/fast-sb3.js:9-11).
const EOCD_SIG: u32 = 0x0605_4b50;
const CD_SIG: u32 = 0x0201_4b50;
const LOCAL_SIG: u32 = 0x0403_4b50;

const METHOD_STORED: u16 = 0;
const METHOD_DEFLATE: u16 = 8;

/// General-purpose bit 11: filename and comment are UTF-8 encoded.
const FLAG_UTF8: u16 = 0x0800;
/// Version needed to extract: 2.0 (supports DEFLATE).
const VERSION_20: u16 = 20;

/// Compression method used when writing `.sb3` ZIP archives.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ZipCompression {
    /// ZIP method 0 (uncompressed).
    Stored,
    /// ZIP method 8 (raw DEFLATE, default for `.sb3`).
    #[default]
    Deflate,
}

/// Errors produced while reading or writing `.sb3` archives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sb3Error {
    InvalidZip(String),
    UnsupportedCompression {
        entry: String,
        method: u16,
    },
    DecompressionFailed {
        entry: String,
        message: String,
    },
    CrcMismatch {
        entry: String,
        expected: u32,
        actual: u32,
    },
    SizeMismatch {
        entry: String,
        expected: u32,
        actual: usize,
    },
    MissingProjectJson,
    InvalidProjectJson(String),
    ArchiveTooLarge(String),
    /// A malicious-project ceiling refused the archive (`project_guard::ProjectLimits`).
    Rejected(ProjectRejected),
}

impl fmt::Display for Sb3Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidZip(msg) => write!(f, "invalid ZIP archive: {msg}"),
            Self::UnsupportedCompression { entry, method } => {
                write!(
                    f,
                    "unsupported ZIP compression method {method} for entry '{entry}'"
                )
            }
            Self::DecompressionFailed { entry, message } => {
                write!(f, "failed to decompress entry '{entry}': {message}")
            }
            Self::CrcMismatch {
                entry,
                expected,
                actual,
            } => write!(
                f,
                "CRC32 mismatch for entry '{entry}': expected 0x{expected:08x}, got 0x{actual:08x}"
            ),
            Self::SizeMismatch {
                entry,
                expected,
                actual,
            } => write!(
                f,
                "uncompressed size mismatch for entry '{entry}': expected {expected}, got {actual}"
            ),
            Self::MissingProjectJson => write!(f, "missing project.json in .sb3 archive"),
            Self::InvalidProjectJson(msg) => write!(f, "invalid project.json: {msg}"),
            Self::ArchiveTooLarge(msg) => write!(f, "archive exceeds ZIP32 limits: {msg}"),
            Self::Rejected(err) => f.write_str(err.message()),
        }
    }
}

impl From<ProjectRejected> for Sb3Error {
    fn from(err: ProjectRejected) -> Self {
        Self::Rejected(err)
    }
}

impl std::error::Error for Sb3Error {}

/// Decoded `.sb3` project containing `project.json` and all binary asset payloads keyed by filename
/// (typically `<md5>.<ext>`).
#[derive(Clone, Debug, PartialEq)]
pub struct Sb3Project {
    pub project_json: Value,
    pub assets: HashMap<String, Vec<u8>>,
}

/// Two-tier asset loading plan matching RustWarp's fast-load architecture (`web/early-preload.js`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetLoadPlan {
    /// Current stage backdrop and each sprite's active `currentCostume` (needed for first frame).
    pub priority_assets: Vec<String>,
    /// Remaining non-active costumes first, followed by all sounds last.
    pub deferred_assets: Vec<String>,
}

#[derive(Clone, Debug)]
struct ZipCentralEntry {
    name: String,
    method: u16,
    crc32: u32,
    comp_size: u32,
    uncomp_size: u32,
    local_offset: u32,
}

fn read_u16_le(bytes: &[u8], offset: usize) -> Result<u16, Sb3Error> {
    let slice = bytes
        .get(offset..offset + 2)
        .ok_or_else(|| Sb3Error::InvalidZip("unexpected EOF reading u16".into()))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Result<u32, Sb3Error> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| Sb3Error::InvalidZip("unexpected EOF reading u32".into()))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn crc32(data: &[u8]) -> u32 {
    let mut hasher = Crc::new();
    hasher.update(data);
    hasher.sum()
}

/// Locate the End of Central Directory (EOCD) record, scanning backwards over the optional
/// 0..=65535 byte archive comment (`web/fast-sb3.js:15-24`).
fn find_eocd(bytes: &[u8]) -> Option<usize> {
    let len = bytes.len();
    if len < 22 {
        return None;
    }
    let min_pos = len.saturating_sub(22 + 65_535);
    let mut pos = len - 22;
    loop {
        if read_u32_le(bytes, pos).ok() == Some(EOCD_SIG) {
            let comment_len = read_u16_le(bytes, pos + 20).ok()? as usize;
            if pos + 22 + comment_len == len {
                return Some(pos);
            }
        }
        if pos == min_pos {
            break;
        }
        pos -= 1;
    }
    None
}

/// Parse all Central Directory entries from a ZIP32 archive (`web/fast-sb3.js:26-61`).
fn parse_central_directory(bytes: &[u8]) -> Result<Vec<ZipCentralEntry>, Sb3Error> {
    if bytes.len() < 22 {
        return Err(Sb3Error::InvalidZip("archive shorter than 22 bytes".into()));
    }
    let eocd = find_eocd(bytes).ok_or_else(|| {
        Sb3Error::InvalidZip("end of central directory signature not found".into())
    })?;

    let entry_count = read_u16_le(bytes, eocd + 10)?;
    let cd_size = read_u32_le(bytes, eocd + 12)?;
    let cd_offset = read_u32_le(bytes, eocd + 16)?;

    if entry_count == 0xffff || cd_size == 0xffff_ffff || cd_offset == 0xffff_ffff {
        return Err(Sb3Error::InvalidZip(
            "Zip64 archives are not supported".into(),
        ));
    }

    let cd_start = cd_offset as usize;
    let cd_end = cd_start
        .checked_add(cd_size as usize)
        .ok_or_else(|| Sb3Error::InvalidZip("central directory offset overflow".into()))?;
    if cd_end > bytes.len() || cd_end > eocd {
        return Err(Sb3Error::InvalidZip(
            "central directory extends past archive bounds".into(),
        ));
    }

    let mut entries = Vec::with_capacity(entry_count as usize);
    let mut pos = cd_start;
    for _ in 0..entry_count {
        if pos + 46 > cd_end || read_u32_le(bytes, pos)? != CD_SIG {
            return Err(Sb3Error::InvalidZip(
                "invalid or truncated central directory header".into(),
            ));
        }
        let method = read_u16_le(bytes, pos + 10)?;
        let entry_crc = read_u32_le(bytes, pos + 16)?;
        let comp_size = read_u32_le(bytes, pos + 20)?;
        let uncomp_size = read_u32_le(bytes, pos + 24)?;
        let name_len = read_u16_le(bytes, pos + 28)? as usize;
        let extra_len = read_u16_le(bytes, pos + 30)? as usize;
        let comment_len = read_u16_le(bytes, pos + 32)? as usize;
        let local_offset = read_u32_le(bytes, pos + 42)?;

        if comp_size == 0xffff_ffff || uncomp_size == 0xffff_ffff || local_offset == 0xffff_ffff {
            return Err(Sb3Error::InvalidZip(
                "Zip64 entry fields are not supported".into(),
            ));
        }

        let name_start = pos + 46;
        let name_end = name_start
            .checked_add(name_len)
            .ok_or_else(|| Sb3Error::InvalidZip("entry name length overflow".into()))?;
        let next_pos = name_end
            .checked_add(extra_len)
            .and_then(|v| v.checked_add(comment_len))
            .ok_or_else(|| {
                Sb3Error::InvalidZip("central directory entry length overflow".into())
            })?;
        if next_pos > cd_end {
            return Err(Sb3Error::InvalidZip(
                "central directory entry extends past central directory".into(),
            ));
        }

        let name = String::from_utf8(bytes[name_start..name_end].to_vec())
            .map_err(|e| Sb3Error::InvalidZip(format!("non-UTF-8 entry name: {e}")))?;

        entries.push(ZipCentralEntry {
            name,
            method,
            crc32: entry_crc,
            comp_size,
            uncomp_size,
            local_offset,
        });
        pos = next_pos;
    }

    Ok(entries)
}

/// Extract one entry, inflating no more than the ceilings allow.
///
/// A zip bomb hides its real cost inside the deflate streams, so the declared sizes from the
/// central directory are not enough: this reads at most `limits.max_entry_bytes` per entry, which
/// refuses a lying header before the whole payload is allocated (`project_guard::guard_entry`).
fn extract_entry_limited(
    bytes: &[u8],
    entry: &ZipCentralEntry,
    limits: ProjectLimits,
) -> Result<Vec<u8>, Sb3Error> {
    guard_entry(
        &entry.name,
        entry.comp_size as usize,
        entry.uncomp_size as usize,
        limits,
    )?;
    let off = entry.local_offset as usize;
    if off.checked_add(30).is_none_or(|end| end > bytes.len())
        || read_u32_le(bytes, off)? != LOCAL_SIG
    {
        return Err(Sb3Error::InvalidZip(format!(
            "invalid local file header for '{}'",
            entry.name
        )));
    }

    let local_name_len = read_u16_le(bytes, off + 26)? as usize;
    let local_extra_len = read_u16_le(bytes, off + 28)? as usize;
    let data_start = off
        .checked_add(30)
        .and_then(|v| v.checked_add(local_name_len))
        .and_then(|v| v.checked_add(local_extra_len))
        .ok_or_else(|| Sb3Error::InvalidZip("local header offset overflow".into()))?;
    let data_end = data_start
        .checked_add(entry.comp_size as usize)
        .ok_or_else(|| Sb3Error::InvalidZip("compressed entry length overflow".into()))?;
    if data_end > bytes.len() {
        return Err(Sb3Error::InvalidZip(format!(
            "truncated payload for entry '{}'",
            entry.name
        )));
    }

    let payload = &bytes[data_start..data_end];
    let uncompressed = match entry.method {
        METHOD_STORED => payload.to_vec(),
        METHOD_DEFLATE => {
            // `take` bounds the inflate: a stream that expands past the ceiling stops immediately
            // instead of growing the buffer until the process runs out of memory.
            let budget = u64::try_from(limits.max_entry_bytes)
                .unwrap_or(u64::MAX)
                .saturating_add(1);
            let mut decoder = DeflateDecoder::new(payload).take(budget);
            // `uncomp_size` is attacker-controlled, so cap the pre-allocation too.
            let capacity = (entry.uncomp_size as usize).min(limits.max_entry_bytes);
            let mut out = Vec::with_capacity(capacity);
            decoder
                .read_to_end(&mut out)
                .map_err(|err| Sb3Error::DecompressionFailed {
                    entry: entry.name.clone(),
                    message: err.to_string(),
                })?;
            if out.len() > limits.max_entry_bytes {
                return Err(ProjectRejected::new(format!(
                    "'{}' expands past the {} file limit.",
                    entry.name,
                    limits.max_entry_bytes / (1024 * 1024)
                ))
                .into());
            }
            out
        }
        method => {
            return Err(Sb3Error::UnsupportedCompression {
                entry: entry.name.clone(),
                method,
            });
        }
    };

    if uncompressed.len() != entry.uncomp_size as usize {
        return Err(Sb3Error::SizeMismatch {
            entry: entry.name.clone(),
            expected: entry.uncomp_size,
            actual: uncompressed.len(),
        });
    }

    let actual_crc = crc32(&uncompressed);
    if actual_crc != entry.crc32 {
        return Err(Sb3Error::CrcMismatch {
            entry: entry.name.clone(),
            expected: entry.crc32,
            actual: actual_crc,
        });
    }

    Ok(uncompressed)
}

/// Strip unescaped `\b` and `\u0008` sequences from `project.json` text.
///
/// Mirrors `web/fast-sb3.js:122-130` and `scratch-parser/lib/parse.js:21-35`:
/// when a sequence of backslashes immediately precedes `b` or `u0008`, an odd count of
/// backslashes means the final `\b` / `\u0008` is an actual backspace escape and is removed,
/// while an even count means the backslashes are escaped literals and stay untouched.
pub(crate) fn strip_backspace_control_chars(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'\\' {
            let run_start = i;
            while i < bytes.len() && bytes[i] == b'\\' {
                i += 1;
            }
            let backslash_count = i - run_start;
            if backslash_count % 2 == 1 {
                if bytes.get(i) == Some(&b'b') {
                    // Emit all preceding paired backslashes, drop `\b`.
                    out.push_str(&input[run_start..i - 1]);
                    i += 1;
                    continue;
                }
                if bytes.get(i..i + 5) == Some(b"u0008") {
                    // Emit all preceding paired backslashes, drop `\u0008`.
                    out.push_str(&input[run_start..i - 1]);
                    i += 5;
                    continue;
                }
            }
            out.push_str(&input[run_start..i]);
        } else {
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }

    out
}

/// Return `Some(prefix)` if `name` is `project.json` or `<single_dir>/project.json`
/// (`web/fast-sb3.js:238-245`).
///
/// Must accept exactly the names [`crate::project_guard::is_project_json_name`] accepts: the
/// duplicate guard refuses a second candidate by that predicate, so a spelling the reader selects
/// here but the guard does not count is a second, unguarded `project.json` (bug #37).
fn match_project_json_prefix(name: &str) -> Option<&str> {
    if name == "project.json" {
        return Some("");
    }
    let prefix = name.strip_suffix("project.json")?;
    if let Some(dir) = prefix.strip_suffix('/')
        && !dir.contains('/')
    {
        return Some(prefix);
    }
    None
}

fn find_project_json_entry(entries: &[ZipCentralEntry]) -> Option<(usize, String)> {
    if let Some(idx) = entries.iter().position(|e| e.name == "project.json") {
        return Some((idx, String::new()));
    }
    for (idx, entry) in entries.iter().enumerate() {
        if let Some(prefix) = match_project_json_prefix(&entry.name) {
            return Some((idx, prefix.to_owned()));
        }
    }
    None
}

/// Return `Some(prefix)` if `name` is `sprite.json` or `<single_dir>/sprite.json`, the layout
/// scratch-parser's `unzip.js` accepts for `vm.addSprite`.
///
/// Must accept exactly what `project_guard::guard_duplicate_entries` counts as a `sprite.json`:
/// `/sprite.json` has an empty "directory", and the reference regex (`web/project-guard.js:193`)
/// and this reader both select it.
fn match_sprite_json_prefix(name: &str) -> Option<&str> {
    if name == "sprite.json" {
        return Some("");
    }
    let prefix = name.strip_suffix("sprite.json")?;
    if let Some(dir) = prefix.strip_suffix('/')
        && !dir.contains('/')
    {
        return Some(prefix);
    }
    None
}

fn find_sprite_json_entry(entries: &[ZipCentralEntry]) -> Option<(usize, String)> {
    if let Some(idx) = entries.iter().position(|e| e.name == "sprite.json") {
        return Some((idx, String::new()));
    }
    for (idx, entry) in entries.iter().enumerate() {
        if let Some(prefix) = match_sprite_json_prefix(&entry.name) {
            return Some((idx, prefix.to_owned()));
        }
    }
    None
}

fn parse_project_json_bytes(raw: &[u8]) -> Result<Value, Sb3Error> {
    let text = std::str::from_utf8(raw)
        .map_err(|e| Sb3Error::InvalidProjectJson(format!("project.json is not UTF-8: {e}")))?;
    let cleaned = strip_backspace_control_chars(text);
    serde_json::from_str(&cleaned).map_err(|e| Sb3Error::InvalidProjectJson(e.to_string()))
}

struct WrittenCentralRecord {
    name: String,
    method: u16,
    crc32: u32,
    comp_size: u32,
    uncomp_size: u32,
    local_offset: u32,
}

fn write_zip_entries(
    entries: &[(&str, &[u8])],
    compression: ZipCompression,
) -> Result<Vec<u8>, Sb3Error> {
    if entries.len() >= u16::MAX as usize {
        return Err(Sb3Error::ArchiveTooLarge(
            "entry count exceeds ZIP32 maximum (65534)".into(),
        ));
    }

    let mut out = Vec::new();
    let mut records = Vec::with_capacity(entries.len());

    for &(name, data) in entries {
        let name_bytes = name.as_bytes();
        if name_bytes.len() > u16::MAX as usize {
            return Err(Sb3Error::ArchiveTooLarge(format!(
                "entry name '{name}' exceeds 65535 bytes"
            )));
        }
        let uncomp_size = u32::try_from(data.len()).map_err(|_| {
            Sb3Error::ArchiveTooLarge(format!("entry '{name}' exceeds 4 GiB ZIP32 limit"))
        })?;
        let local_offset = u32::try_from(out.len()).map_err(|_| {
            Sb3Error::ArchiveTooLarge("archive offset exceeds 4 GiB ZIP32 limit".into())
        })?;
        let entry_crc = crc32(data);

        let (method, compressed_buf): (u16, Vec<u8>) = match compression {
            ZipCompression::Stored => (METHOD_STORED, Vec::new()),
            ZipCompression::Deflate => {
                let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
                encoder
                    .write_all(data)
                    .map_err(|e| Sb3Error::DecompressionFailed {
                        entry: name.to_owned(),
                        message: e.to_string(),
                    })?;
                let deflated = encoder
                    .finish()
                    .map_err(|e| Sb3Error::DecompressionFailed {
                        entry: name.to_owned(),
                        message: e.to_string(),
                    })?;
                (METHOD_DEFLATE, deflated)
            }
        };

        let payload: &[u8] = match compression {
            ZipCompression::Stored => data,
            ZipCompression::Deflate => &compressed_buf,
        };
        let comp_size = u32::try_from(payload.len()).map_err(|_| {
            Sb3Error::ArchiveTooLarge(format!(
                "compressed entry '{name}' exceeds 4 GiB ZIP32 limit"
            ))
        })?;

        // Local File Header (30 bytes + filename + payload).
        out.extend_from_slice(&LOCAL_SIG.to_le_bytes());
        out.extend_from_slice(&VERSION_20.to_le_bytes());
        out.extend_from_slice(&FLAG_UTF8.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time (deterministic)
        out.extend_from_slice(&0u16.to_le_bytes()); // mod date (deterministic)
        out.extend_from_slice(&entry_crc.to_le_bytes());
        out.extend_from_slice(&comp_size.to_le_bytes());
        out.extend_from_slice(&uncomp_size.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(payload);

        records.push(WrittenCentralRecord {
            name: name.to_owned(),
            method,
            crc32: entry_crc,
            comp_size,
            uncomp_size,
            local_offset,
        });
    }

    let cd_offset = u32::try_from(out.len()).map_err(|_| {
        Sb3Error::ArchiveTooLarge("central directory offset exceeds 4 GiB ZIP32 limit".into())
    })?;

    // Central Directory Headers (46 bytes + filename each).
    for rec in &records {
        let name_bytes = rec.name.as_bytes();
        out.extend_from_slice(&CD_SIG.to_le_bytes());
        out.extend_from_slice(&VERSION_20.to_le_bytes()); // version made by
        out.extend_from_slice(&VERSION_20.to_le_bytes()); // version needed
        out.extend_from_slice(&FLAG_UTF8.to_le_bytes());
        out.extend_from_slice(&rec.method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0u16.to_le_bytes()); // mod date
        out.extend_from_slice(&rec.crc32.to_le_bytes());
        out.extend_from_slice(&rec.comp_size.to_le_bytes());
        out.extend_from_slice(&rec.uncomp_size.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(&0u16.to_le_bytes()); // comment len
        out.extend_from_slice(&0u16.to_le_bytes()); // disk number start
        out.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        out.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        out.extend_from_slice(&rec.local_offset.to_le_bytes());
        out.extend_from_slice(name_bytes);
    }

    let cd_size = u32::try_from(out.len() - cd_offset as usize).map_err(|_| {
        Sb3Error::ArchiveTooLarge("central directory size exceeds 4 GiB ZIP32 limit".into())
    })?;
    let entry_count = records.len() as u16;

    // End of Central Directory (22 bytes).
    out.extend_from_slice(&EOCD_SIG.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // disk number
    out.extend_from_slice(&0u16.to_le_bytes()); // disk with CD
    out.extend_from_slice(&entry_count.to_le_bytes());
    out.extend_from_slice(&entry_count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // comment len

    Ok(out)
}

impl Sb3Project {
    /// Create a new `Sb3Project` from parsed `project.json` and binary assets.
    pub fn new(project_json: Value, assets: HashMap<String, Vec<u8>>) -> Self {
        Self {
            project_json,
            assets,
        }
    }

    /// Fast-path extraction of only `project.json` without decompressing any binary assets
    /// (`web/fast-sb3.js:extractProjectJson`).
    pub fn extract_project_json(bytes: &[u8]) -> Result<Value, Sb3Error> {
        Self::extract_project_json_limited(bytes, ProjectLimits::default())
    }

    /// [`Self::extract_project_json`] with explicit malicious-project ceilings.
    pub fn extract_project_json_limited(
        bytes: &[u8],
        limits: ProjectLimits,
    ) -> Result<Value, Sb3Error> {
        crate::project_guard::guard_archive(bytes, limits)?;
        let entries = parse_central_directory(bytes)?;
        if entries.len() > limits.max_zip_entries {
            return Err(ProjectRejected::new(format!(
                "The project archive has more than {} files.",
                limits.max_zip_entries
            ))
            .into());
        }
        // A duplicated path lets the guard read one entry while the VM reads another (#37).
        guard_duplicate_entries(entries.iter().map(|entry| entry.name.as_str()))?;
        let (idx, _) = find_project_json_entry(&entries).ok_or(Sb3Error::MissingProjectJson)?;
        let raw = extract_entry_limited(bytes, &entries[idx], limits)?;
        guard_project_json_bytes(raw.len(), limits)?;
        parse_project_json_bytes(&raw)
    }

    /// Parse a `.sb3` ZIP archive into `project.json` and all binary MD5 assets.
    ///
    /// Supports Stored (0) and Deflate (8) entries and validates uncompressed sizes and CRC32.
    pub fn from_zip_bytes(bytes: &[u8]) -> Result<Self, Sb3Error> {
        Self::from_zip_bytes_limited(bytes, ProjectLimits::default(), false)
    }

    /// [`Self::from_zip_bytes`] with explicit ceilings.
    ///
    /// `validate_blocks` walks each target's block graph (`project_guard::guard_project_json`)
    /// and must be `true` in editor mode only: the player never builds a workspace, so a project
    /// TurboWarp's player runs must keep loading there. This is a read-only check, so it can run
    /// before the UI thread hands the archive to the runtime.
    pub fn from_zip_bytes_limited(
        bytes: &[u8],
        limits: ProjectLimits,
        validate_blocks: bool,
    ) -> Result<Self, Sb3Error> {
        crate::project_guard::guard_archive(bytes, limits)?;
        let entries = parse_central_directory(bytes)?;
        if entries.len() > limits.max_zip_entries {
            return Err(ProjectRejected::new(format!(
                "The project archive has more than {} files.",
                limits.max_zip_entries
            ))
            .into());
        }
        // A duplicated path lets the guard read one entry while the VM reads another (#37).
        guard_duplicate_entries(entries.iter().map(|entry| entry.name.as_str()))?;
        // Every declared size is checked from the headers before anything is inflated, so a zip
        // bomb is refused without spending the memory it asks for.
        let mut declared_total = 0usize;
        for entry in &entries {
            guard_entry(
                &entry.name,
                entry.comp_size as usize,
                entry.uncomp_size as usize,
                limits,
            )?;
            declared_total = declared_total.saturating_add(entry.uncomp_size as usize);
        }
        if declared_total > limits.max_uncompressed_total {
            return Err(ProjectRejected::new(format!(
                "The project expands to more than {}.",
                limits.max_uncompressed_total / (1024 * 1024)
            ))
            .into());
        }

        let (project_idx, root_prefix) =
            find_project_json_entry(&entries).ok_or(Sb3Error::MissingProjectJson)?;

        let project_raw = extract_entry_limited(bytes, &entries[project_idx], limits)?;
        guard_project_json_bytes(project_raw.len(), limits)?;
        let project_json = parse_project_json_bytes(&project_raw)?;
        guard_project_json(&project_json, limits, validate_blocks)?;

        let mut assets = HashMap::new();
        let mut inflated_total = project_raw.len();
        for (idx, entry) in entries.iter().enumerate() {
            if idx == project_idx || entry.name.ends_with('/') {
                continue;
            }
            let normalized_name = if root_prefix.is_empty() {
                entry.name.as_str()
            } else {
                match entry.name.strip_prefix(&root_prefix) {
                    Some(stripped) if !stripped.is_empty() => stripped,
                    _ => continue,
                }
            };
            let data = extract_entry_limited(bytes, entry, limits)?;
            inflated_total = inflated_total.saturating_add(data.len());
            if inflated_total > limits.max_uncompressed_total {
                return Err(ProjectRejected::new(format!(
                    "The project expands to more than {}.",
                    limits.max_uncompressed_total / (1024 * 1024)
                ))
                .into());
            }
            // An SVG costume is bounded by its byte size in `guard_entry`; the element count and
            // nesting are only knowable once it is inflated (bug #51).
            if entry.name.to_ascii_lowercase().ends_with(".svg") {
                guard_svg_upload(normalized_name, &data, limits)?;
            }
            assets.insert(normalized_name.to_owned(), data);
        }
        guard_asset_total(&assets, limits)?;

        Ok(Self {
            project_json,
            assets,
        })
    }

    /// Parse and validate a `.sprite3` archive without touching a VM.
    ///
    /// `vm.addSprite` hands the raw bytes to scratch-parser, which reads `sprite.json` and every
    /// asset — no malicious-project guard ran on that path at all (bug #50). This inflates the
    /// archive under the same ceilings as a project (`guard_entry`, the total budget, duplicate
    /// entry names) and validates the single sprite's lists, blocks, `next` cycles and SVG
    /// costumes before the bytes reach the VM.
    ///
    /// `validate_blocks` is `true` in editor mode, like [`Self::from_zip_bytes_limited`]: the
    /// player never builds a workspace, so the block-graph walk is skipped there.
    pub fn sprite_from_zip_bytes_limited(
        bytes: &[u8],
        limits: ProjectLimits,
        validate_blocks: bool,
    ) -> Result<Self, Sb3Error> {
        crate::project_guard::guard_archive(bytes, limits)?;
        let entries = parse_central_directory(bytes)?;
        if entries.len() > limits.max_zip_entries {
            return Err(ProjectRejected::new(format!(
                "The project archive has more than {} files.",
                limits.max_zip_entries
            ))
            .into());
        }
        guard_duplicate_entries(entries.iter().map(|entry| entry.name.as_str()))?;
        let mut declared_total = 0usize;
        for entry in &entries {
            guard_entry(
                &entry.name,
                entry.comp_size as usize,
                entry.uncomp_size as usize,
                limits,
            )?;
            declared_total = declared_total.saturating_add(entry.uncomp_size as usize);
        }
        if declared_total > limits.max_uncompressed_total {
            return Err(ProjectRejected::new(format!(
                "The project expands to more than {}.",
                limits.max_uncompressed_total / (1024 * 1024)
            ))
            .into());
        }

        let (sprite_idx, root_prefix) =
            find_sprite_json_entry(&entries).ok_or(Sb3Error::MissingProjectJson)?;
        let raw = extract_entry_limited(bytes, &entries[sprite_idx], limits)?;
        guard_project_json_bytes(raw.len(), limits)?;
        let sprite_json = parse_project_json_bytes(&raw)?;
        guard_sprite_json(&sprite_json, limits, validate_blocks)?;

        let mut assets = HashMap::new();
        let mut inflated_total = raw.len();
        for (idx, entry) in entries.iter().enumerate() {
            if idx == sprite_idx || entry.name.ends_with('/') {
                continue;
            }
            let normalized_name = if root_prefix.is_empty() {
                entry.name.as_str()
            } else {
                match entry.name.strip_prefix(&root_prefix) {
                    Some(stripped) if !stripped.is_empty() => stripped,
                    _ => continue,
                }
            };
            let data = extract_entry_limited(bytes, entry, limits)?;
            inflated_total = inflated_total.saturating_add(data.len());
            if inflated_total > limits.max_uncompressed_total {
                return Err(ProjectRejected::new(format!(
                    "The project expands to more than {}.",
                    limits.max_uncompressed_total / (1024 * 1024)
                ))
                .into());
            }
            if entry.name.to_ascii_lowercase().ends_with(".svg") {
                guard_svg_upload(normalized_name, &data, limits)?;
            }
            assets.insert(normalized_name.to_owned(), data);
        }
        guard_asset_total(&assets, limits)?;

        // The VM stores a sprite as a one-target project, so expose the same shape to callers.
        let project_json = serde_json::json!({ "targets": [sprite_json] });
        Ok(Self {
            project_json,
            assets,
        })
    }

    /// Serialize this project into a deterministic `.sb3` ZIP archive (DEFLATE compression).
    pub fn to_zip_bytes(&self) -> Result<Vec<u8>, Sb3Error> {
        self.to_zip_bytes_with_compression(ZipCompression::Deflate)
    }

    /// Serialize this project into a deterministic `.sb3` ZIP archive with the specified
    /// [`ZipCompression`] method (`Stored` or `Deflate`).
    ///
    /// `project.json` is written first, followed by assets sorted lexicographically by key so
    /// identical projects produce byte-identical archives.
    pub fn to_zip_bytes_with_compression(
        &self,
        compression: ZipCompression,
    ) -> Result<Vec<u8>, Sb3Error> {
        let project_bytes = serde_json::to_vec(&self.project_json)
            .map_err(|e| Sb3Error::InvalidProjectJson(e.to_string()))?;

        // Sort asset keys deterministically.
        let sorted_assets: BTreeMap<&str, &[u8]> = self
            .assets
            .iter()
            .filter(|(k, _)| k.as_str() != "project.json")
            .map(|(k, v)| (k.as_str(), v.as_slice()))
            .collect();

        let mut zip_entries: Vec<(&str, &[u8])> = Vec::with_capacity(1 + sorted_assets.len());
        zip_entries.push(("project.json", &project_bytes));
        for (name, data) in sorted_assets {
            zip_entries.push((name, data));
        }

        write_zip_entries(&zip_entries, compression)
    }
}

/// Extract an asset's `md5ext` filename from a Scratch 3 costume or sound JSON object
/// (`web/early-preload.js:189-196`).
fn extract_asset_md5ext(item: &Value) -> Option<String> {
    let obj = item.as_object()?;
    if let Some(md5ext) = obj.get("md5ext").and_then(Value::as_str) {
        let trimmed = md5ext.trim();
        if !trimmed.is_empty() && !trimmed.contains('/') {
            return Some(trimmed.to_owned());
        }
    }
    let asset_id = obj.get("assetId").and_then(Value::as_str)?.trim();
    let data_format = obj.get("dataFormat").and_then(Value::as_str)?.trim();
    if !asset_id.is_empty()
        && !data_format.is_empty()
        && !asset_id.contains('/')
        && !data_format.contains('/')
    {
        return Some(format!("{asset_id}.{data_format}"));
    }
    None
}

/// Plan initial vs. deferred asset loading order from a Scratch 3 `project.json`
/// (ported from `web/early-preload.js:198-233`).
///
/// Order:
/// 1. **`priority_assets`**: Stage's active `currentCostume` (backdrop) first, followed by each
///    sprite's active `currentCostume`.
/// 2. **`deferred_assets`**: Remaining non-active costumes across all targets, followed by all
///    sounds last (audio decoding is deferred until first play or Sound tab).
///
/// Every asset appears at most once across both lists.
pub fn plan_initial_asset_priority(project_json: &Value) -> AssetLoadPlan {
    let Some(targets) = project_json.get("targets").and_then(Value::as_array) else {
        return AssetLoadPlan::default();
    };

    let mut seen: HashSet<String> = HashSet::new();
    let mut priority_assets: Vec<String> = Vec::new();
    let mut deferred_assets: Vec<String> = Vec::new();

    let push_unique = |item: &Value, seen: &mut HashSet<String>, dest: &mut Vec<String>| {
        if let Some(md5ext) = extract_asset_md5ext(item)
            && seen.insert(md5ext.clone())
        {
            dest.push(md5ext);
        }
    };

    // Order stage target(s) ahead of sprites so the initial backdrop is always prioritized first
    // even if a non-standard project.json lists sprites before the stage.
    let stage_first_indices = targets
        .iter()
        .enumerate()
        .filter(|(_, t)| t.get("isStage").and_then(Value::as_bool) == Some(true))
        .map(|(i, _)| i)
        .chain(
            targets
                .iter()
                .enumerate()
                .filter(|(_, t)| t.get("isStage").and_then(Value::as_bool) != Some(true))
                .map(|(i, _)| i),
        )
        .collect::<Vec<_>>();

    // Tier 0 (priority): Active currentCostume of stage and every sprite.
    for &idx in &stage_first_indices {
        let target = &targets[idx];
        let Some(costumes) = target.get("costumes").and_then(Value::as_array) else {
            continue;
        };
        if costumes.is_empty() {
            continue;
        }
        let costume_idx = target
            .get("currentCostume")
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok())
            .filter(|&i| i < costumes.len())
            .unwrap_or(0);
        push_unique(&costumes[costume_idx], &mut seen, &mut priority_assets);
    }

    // Tier 1 (deferred): Remaining costumes across all targets.
    for &idx in &stage_first_indices {
        if let Some(costumes) = targets[idx].get("costumes").and_then(Value::as_array) {
            for costume in costumes {
                push_unique(costume, &mut seen, &mut deferred_assets);
            }
        }
    }

    // Tier 2 (deferred, last): All sounds across all targets.
    for &idx in &stage_first_indices {
        if let Some(sounds) = targets[idx].get("sounds").and_then(Value::as_array) {
            for sound in sounds {
                push_unique(sound, &mut seen, &mut deferred_assets);
            }
        }
    }

    AssetLoadPlan {
        priority_assets,
        deferred_assets,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_project() -> Sb3Project {
        let project_json = json!({
            "targets": [
                {
                    "isStage": true,
                    "name": "Stage",
                    "currentCostume": 1,
                    "costumes": [
                        { "name": "bg0", "assetId": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "dataFormat": "svg", "md5ext": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.svg" },
                        { "name": "bg1", "assetId": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "dataFormat": "svg", "md5ext": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.svg" }
                    ],
                    "sounds": [
                        { "name": "pop", "assetId": "11111111111111111111111111111111", "dataFormat": "wav", "md5ext": "11111111111111111111111111111111.wav" }
                    ]
                },
                {
                    "isStage": false,
                    "name": "Sprite1",
                    "currentCostume": 0,
                    "costumes": [
                        { "name": "cat1", "assetId": "cccccccccccccccccccccccccccccccc", "dataFormat": "svg" },
                        { "name": "cat2", "assetId": "dddddddddddddddddddddddddddddddd", "dataFormat": "png", "md5ext": "dddddddddddddddddddddddddddddddd.png" }
                    ],
                    "sounds": [
                        { "name": "meow", "assetId": "22222222222222222222222222222222", "dataFormat": "wav", "md5ext": "22222222222222222222222222222222.wav" }
                    ]
                }
            ],
            "meta": { "semver": "3.0.0" }
        });

        let mut assets = HashMap::new();
        assets.insert(
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.svg".into(),
            b"<svg id=\"bg0\"/>".to_vec(),
        );
        assets.insert(
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.svg".into(),
            b"<svg id=\"bg1\">".repeat(32),
        );
        assets.insert(
            "11111111111111111111111111111111.wav".into(),
            vec![0x52, 0x49, 0x46, 0x46, 0x00, 0x01, 0x02, 0x03],
        );

        Sb3Project::new(project_json, assets)
    }

    #[test]
    fn sb3_deflate_round_trip_is_deterministic() {
        let project = sample_project();
        let bytes1 = project.to_zip_bytes().expect("deflate zip write");
        let bytes2 = project.to_zip_bytes().expect("deterministic repeat write");
        assert_eq!(bytes1, bytes2, "to_zip_bytes must be deterministic");

        let decoded = Sb3Project::from_zip_bytes(&bytes1).expect("deflate zip read");
        assert_eq!(decoded, project);

        let extracted_json =
            Sb3Project::extract_project_json(&bytes1).expect("fast project.json extract");
        assert_eq!(extracted_json, project.project_json);
    }

    #[test]
    fn sb3_stored_round_trip() {
        let project = sample_project();
        let bytes = project
            .to_zip_bytes_with_compression(ZipCompression::Stored)
            .expect("stored zip write");
        let decoded = Sb3Project::from_zip_bytes(&bytes).expect("stored zip read");
        assert_eq!(decoded, project);
    }

    #[test]
    fn sb3_crc32_mismatch_is_rejected() {
        let project = sample_project();
        let mut bytes = project
            .to_zip_bytes_with_compression(ZipCompression::Stored)
            .expect("stored zip write");

        // Corrupt a byte inside the first stored asset's payload (after local header of project.json).
        let needle = b"<svg id=\"bg0\"/>";
        let pos = bytes
            .windows(needle.len())
            .position(|w| w == needle)
            .expect("stored asset bytes present");
        bytes[pos] ^= 0xff;

        let err = Sb3Project::from_zip_bytes(&bytes).expect_err("corrupted payload must fail CRC");
        assert!(matches!(err, Sb3Error::CrcMismatch { .. }), "got {err:?}");
    }

    #[test]
    fn sb3_invalid_and_truncated_zip_errors() {
        assert!(matches!(
            Sb3Project::from_zip_bytes(b"not a zip"),
            Err(Sb3Error::InvalidZip(_))
        ));

        // Valid ZIP without project.json.
        let no_project_zip =
            write_zip_entries(&[("asset.svg", b"<svg/>")], ZipCompression::Stored).unwrap();
        assert_eq!(
            Sb3Project::from_zip_bytes(&no_project_zip),
            Err(Sb3Error::MissingProjectJson)
        );

        // Truncated central directory.
        let valid = sample_project().to_zip_bytes().unwrap();
        let truncated = &valid[..valid.len() - 10];
        assert!(matches!(
            Sb3Project::from_zip_bytes(truncated),
            Err(Sb3Error::InvalidZip(_))
        ));
    }

    #[test]
    fn sb3_nested_folder_and_backspace_sanitization() {
        let raw_json = br#"{"targets":[],"title":"a\b\\bc\u0008d"}"#;
        let zip = write_zip_entries(
            &[
                ("nested/project.json", raw_json),
                ("nested/abc.svg", b"<svg/>"),
            ],
            ZipCompression::Deflate,
        )
        .unwrap();

        let decoded = Sb3Project::from_zip_bytes(&zip).expect("nested sb3 read");
        assert_eq!(decoded.project_json["title"], json!("a\\bcd"));
        assert_eq!(decoded.assets.get("abc.svg"), Some(&b"<svg/>".to_vec()));
    }

    #[test]
    fn plan_initial_asset_priority_orders_active_costumes_then_deferred_costumes_then_sounds() {
        let project = sample_project();
        let plan = plan_initial_asset_priority(&project.project_json);

        // Stage active costume (index 1: bg1) first, then Sprite1 active costume (index 0: cat1).
        assert_eq!(
            plan.priority_assets,
            vec![
                "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.svg",
                "cccccccccccccccccccccccccccccccc.svg",
            ]
        );
        // Deferred: remaining costumes (bg0, cat2), then sounds (pop, meow).
        assert_eq!(
            plan.deferred_assets,
            vec![
                "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.svg",
                "dddddddddddddddddddddddddddddddd.png",
                "11111111111111111111111111111111.wav",
                "22222222222222222222222222222222.wav",
            ]
        );
    }

    #[test]
    fn plan_initial_asset_priority_deduplicates_shared_assets_and_puts_stage_first() {
        let project_json = json!({
            "targets": [
                {
                    "isStage": false,
                    "name": "Sprite1",
                    "currentCostume": 0,
                    "costumes": [
                        { "md5ext": "shared.svg" },
                        { "md5ext": "sprite_alt.svg" }
                    ],
                    "sounds": [{ "md5ext": "sound1.wav" }]
                },
                {
                    "isStage": true,
                    "name": "Stage",
                    "currentCostume": 99,
                    "costumes": [
                        { "md5ext": "backdrop0.svg" },
                        { "md5ext": "shared.svg" }
                    ],
                    "sounds": [{ "md5ext": "sound1.wav" }]
                }
            ]
        });

        let plan = plan_initial_asset_priority(&project_json);
        // Stage's out-of-range currentCostume falls back to 0 and still comes before Sprite1.
        assert_eq!(plan.priority_assets, vec!["backdrop0.svg", "shared.svg"]);
        // shared.svg is not repeated in deferred; sound1.wav appears only once.
        assert_eq!(plan.deferred_assets, vec!["sprite_alt.svg", "sound1.wav"]);
    }

    #[test]
    fn sb3_handles_eocd_comment_and_rejects_unsupported_compression() {
        let project = sample_project();
        let mut bytes = project
            .to_zip_bytes_with_compression(ZipCompression::Stored)
            .unwrap();

        // Append a ZIP archive comment and update the EOCD comment length field.
        let comment = b"RustWarp archive comment";
        let comment_len_off = bytes.len() - 2;
        bytes[comment_len_off..comment_len_off + 2]
            .copy_from_slice(&(comment.len() as u16).to_le_bytes());
        bytes.extend_from_slice(comment);

        let decoded = Sb3Project::from_zip_bytes(&bytes).expect("ZIP with comment should parse");
        assert_eq!(decoded, project);

        // Mutate the Central Directory compression method of the first entry to 99 (unsupported).
        let eocd = find_eocd(&bytes).unwrap();
        let cd_offset = read_u32_le(&bytes, eocd + 16).unwrap() as usize;
        bytes[cd_offset + 10..cd_offset + 12].copy_from_slice(&99u16.to_le_bytes());
        let err = Sb3Project::from_zip_bytes(&bytes).expect_err("unsupported method must error");
        assert!(
            matches!(err, Sb3Error::UnsupportedCompression { method: 99, .. }),
            "got {err:?}"
        );
    }

    /// The `#700594743` topology: a `next` chain whose tail every root shares.
    fn shared_suffix_blocks(chain: usize, branches: usize) -> Value {
        let mut blocks = serde_json::Map::new();
        for i in 0..chain {
            blocks.insert(
                format!("d{i}"),
                json!({
                    "opcode": "motion_movesteps",
                    "next": if i + 1 < chain { json!(format!("d{}", i + 1)) } else { Value::Null },
                    "inputs": {}, "fields": {}, "shadow": false, "topLevel": false,
                }),
            );
        }
        for i in 0..branches {
            blocks.insert(
                format!("r{i}"),
                json!({
                    "opcode": "event_whenflagclicked",
                    "next": "d0",
                    "inputs": {}, "fields": {}, "shadow": false, "topLevel": true,
                }),
            );
        }
        Value::Object(blocks)
    }

    fn project_with_blocks(blocks: Value) -> Sb3Project {
        Sb3Project::new(
            json!({
                "targets": [
                    {
                        "isStage": true, "name": "Stage", "currentCostume": 0,
                        "costumes": [{"md5ext": "stage.svg"}], "sounds": [], "blocks": blocks,
                    },
                    {
                        "isStage": false, "name": "Sprite1", "currentCostume": 0,
                        "costumes": [{"md5ext": "sprite.svg"}], "sounds": [], "blocks": {},
                    },
                ],
                "meta": {"semver": "3.0.0"},
            }),
            HashMap::from([
                ("stage.svg".to_owned(), b"<svg/>".to_vec()),
                ("sprite.svg".to_owned(), b"<svg/>".to_vec()),
            ]),
        )
    }

    #[test]
    fn sb3_rejects_the_shared_suffix_block_bomb_in_editor_mode() {
        let project = project_with_blocks(shared_suffix_blocks(24, 20));
        let bytes = project
            .to_zip_bytes_with_compression(ZipCompression::Stored)
            .unwrap();
        let err = Sb3Project::from_zip_bytes_limited(&bytes, ProjectLimits::default(), true)
            .expect_err("a shared suffix must be rejected in editor mode");
        assert!(matches!(err, Sb3Error::Rejected(_)), "got {err:?}");
        assert_eq!(err.to_string(), "A block belongs to more than one script.");
    }

    #[test]
    fn sb3_accepts_the_shared_suffix_block_bomb_in_player_mode() {
        // TurboWarp's player never builds a workspace, so #700594743 plays there; so must it here.
        let project = project_with_blocks(shared_suffix_blocks(24, 20));
        let bytes = project
            .to_zip_bytes_with_compression(ZipCompression::Stored)
            .unwrap();
        Sb3Project::from_zip_bytes_limited(&bytes, ProjectLimits::default(), false)
            .expect("player mode must keep loading it");
    }

    #[test]
    fn sb3_rejects_a_cyclic_next_chain() {
        let project = project_with_blocks(json!({
            "a": {"opcode": "event_whenflagclicked", "next": "b", "inputs": {}, "fields": {}, "topLevel": true},
            "b": {"opcode": "motion_movesteps", "next": "a", "inputs": {}, "fields": {}, "topLevel": false},
        }));
        let bytes = project.to_zip_bytes().unwrap();
        let err = Sb3Project::from_zip_bytes_limited(&bytes, ProjectLimits::default(), true)
            .expect_err("a cycle must be rejected");
        assert_eq!(err.to_string(), "Project contains a loop in its scripts.");
    }

    #[test]
    fn sb3_accepts_a_long_linear_next_chain() {
        // 1,411 sequential blocks: the #700594743 playback floor, walked iteratively.
        let mut blocks = serde_json::Map::new();
        for i in 0..1_411 {
            blocks.insert(
                format!("c{i}"),
                json!({
                    "opcode": "motion_movesteps", "next": if i + 1 < 1_411 { json!(format!("c{}", i + 1)) } else { Value::Null },
                    "inputs": {}, "fields": {}, "topLevel": i == 0,
                }),
            );
        }
        let project = project_with_blocks(Value::Object(blocks));
        let bytes = project.to_zip_bytes().unwrap();
        Sb3Project::from_zip_bytes_limited(&bytes, ProjectLimits::default(), true)
            .expect("a linear next chain must walk iteratively");
    }

    #[test]
    fn sb3_rejects_an_archive_above_the_compressed_ceiling() {
        let limits = ProjectLimits {
            max_compressed_bytes: 64,
            ..ProjectLimits::default()
        };
        let bytes = sample_project().to_zip_bytes().unwrap();
        assert!(bytes.len() > 64);
        let err = Sb3Project::from_zip_bytes_limited(&bytes, limits, false)
            .expect_err("an oversized archive must be rejected");
        assert!(matches!(err, Sb3Error::Rejected(_)), "got {err:?}");
    }

    #[test]
    fn sb3_rejects_a_declared_zip_bomb_without_inflating_it() {
        let project = sample_project();
        let mut bytes = project.to_zip_bytes().unwrap();
        // Rewrite the central directory's declared uncompressed sizes: 3 assets × 100 MB.
        let eocd = find_eocd(&bytes).unwrap();
        let entry_count = read_u16_le(&bytes, eocd + 10).unwrap() as usize;
        let mut pos = read_u32_le(&bytes, eocd + 16).unwrap() as usize;
        for _ in 0..entry_count {
            let name_len = read_u16_le(&bytes, pos + 28).unwrap() as usize;
            let extra_len = read_u16_le(&bytes, pos + 30).unwrap() as usize;
            let comment_len = read_u16_le(&bytes, pos + 32).unwrap() as usize;
            bytes[pos + 24..pos + 28].copy_from_slice(&(100u32 * 1024 * 1024).to_le_bytes());
            pos += 46 + name_len + extra_len + comment_len;
        }
        let err = Sb3Project::from_zip_bytes_limited(&bytes, ProjectLimits::default(), false)
            .expect_err("a zip bomb must be rejected from its headers");
        assert!(matches!(err, Sb3Error::Rejected(_)), "got {err:?}");
    }

    #[test]
    fn sb3_rejects_a_huge_project_json_entry() {
        let project = sample_project();
        let mut bytes = project.to_zip_bytes().unwrap();
        let eocd = find_eocd(&bytes).unwrap();
        let cd_offset = read_u32_le(&bytes, eocd + 16).unwrap() as usize;
        // project.json is written first.
        bytes[cd_offset + 24..cd_offset + 28].copy_from_slice(
            &((ProjectLimits::default().max_project_json_bytes as u32) + 1).to_le_bytes(),
        );
        let err = Sb3Project::from_zip_bytes_limited(&bytes, ProjectLimits::default(), false)
            .expect_err("an oversized project.json must be rejected");
        assert!(matches!(err, Sb3Error::Rejected(_)), "got {err:?}");
    }

    #[test]
    fn sb3_rejects_a_huge_list_and_too_many_targets() {
        let mut project = project_with_blocks(json!({}));
        project.project_json["targets"][0]["lists"] = json!({
            "big": ["big", vec!["x"; ProjectLimits::default().max_list_items + 1]],
        });
        let bytes = project.to_zip_bytes().unwrap();
        let err = Sb3Project::from_zip_bytes_limited(&bytes, ProjectLimits::default(), false)
            .expect_err("a huge list must be rejected");
        assert!(err.to_string().contains("items"), "got {err}");

        let mut project = project_with_blocks(json!({}));
        let targets = (0..ProjectLimits::default().max_targets + 1)
            .map(|_| json!({"blocks": {}}))
            .collect::<Vec<_>>();
        project.project_json["targets"] = Value::Array(targets);
        let bytes = project.to_zip_bytes().unwrap();
        let err = Sb3Project::from_zip_bytes_limited(&bytes, ProjectLimits::default(), false)
            .expect_err("too many targets must be rejected");
        assert!(err.to_string().contains("sprites"), "got {err}");
    }

    /// Build a ZIP from explicit (name, bytes) pairs using the crate's own writer.
    fn zip_from_entries(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let refs: Vec<(&str, &[u8])> = entries
            .iter()
            .map(|(name, bytes)| (*name, bytes.as_slice()))
            .collect();
        write_zip_entries(&refs, ZipCompression::Stored).expect("write test zip")
    }

    #[test]
    fn sb3_rejects_duplicate_project_json_entries() {
        // The #37 attachment: a benign `project.json` plus a malicious `dir/project.json`.
        let bytes = zip_from_entries(&[
            ("dir/project.json", br#"{"targets":[]}"#.to_vec()),
            ("project.json", b"{}".to_vec()),
        ]);
        let err = Sb3Project::from_zip_bytes_limited(&bytes, ProjectLimits::default(), false)
            .expect_err("a shadowed project.json must be rejected");
        assert!(
            err.to_string().contains("more than one project.json"),
            "got {err}"
        );
    }

    #[test]
    fn sb3_rejects_any_repeated_entry_name() {
        let bytes = zip_from_entries(&[
            ("project.json", br#"{"targets":[]}"#.to_vec()),
            ("a.svg", b"<svg/>".to_vec()),
            ("a.svg", b"<svg/>".to_vec()),
        ]);
        let err = Sb3Project::from_zip_bytes_limited(&bytes, ProjectLimits::default(), false)
            .expect_err("a repeated entry must be rejected");
        assert!(err.to_string().contains("more than one"), "got {err}");
    }

    #[test]
    fn sb3_rejects_a_leading_slash_project_json_shadow() {
        // Pinned from `the_duplicate_guard_covers_every_project_json_candidate`: `/project.json`
        // has an empty "directory", so `([^/]*\/)?` (`web/project-guard.js:140`) matches it and
        // the reader selects it. The guard must refuse a second candidate, or the benign copy is
        // validated while `scratch-parser` opens the malicious one (#37).
        let bytes = zip_from_entries(&[
            (
                "/project.json",
                br#"{"targets":[{"blocks":{"a":{"next":"a","topLevel":true}}}]}"#.to_vec(),
            ),
            ("project.json", br#"{"targets":[]}"#.to_vec()),
        ]);
        let err = Sb3Project::from_zip_bytes_limited(&bytes, ProjectLimits::default(), true)
            .expect_err("a `/project.json` shadow must be rejected");
        assert_eq!(
            err.to_string(),
            "The archive contains more than one project.json."
        );

        // The other order must be refused too: the guard cannot depend on entry order.
        let bytes = zip_from_entries(&[
            ("project.json", br#"{"targets":[]}"#.to_vec()),
            (
                "/project.json",
                br#"{"targets":[{"blocks":{"a":{"next":"a","topLevel":true}}}]}"#.to_vec(),
            ),
        ]);
        assert_eq!(
            Sb3Project::from_zip_bytes_limited(&bytes, ProjectLimits::default(), true)
                .unwrap_err()
                .to_string(),
            "The archive contains more than one project.json."
        );
    }

    #[test]
    fn sprite_archive_rejects_a_huge_list() {
        // The #50 attachment: a sprite.json with a 200,000+ item list.
        let sprite = json!({
            "isStage": false, "name": "Sprite1", "blocks": {}, "variables": {},
            "costumes": [], "sounds": [],
            "lists": {"var_big": ["big", vec![0; ProjectLimits::default().max_list_items + 1]]},
        });
        let sprite_bytes = serde_json::to_vec(&sprite).unwrap();
        let bytes = zip_from_entries(&[("sprite.json", sprite_bytes.clone())]);
        let err = Sb3Project::sprite_from_zip_bytes_limited(&bytes, ProjectLimits::default(), true)
            .expect_err("a sprite with an oversized list must be rejected");
        assert!(err.to_string().contains("items"), "got {err}");
    }

    #[test]
    fn sprite_archive_rejects_a_cyclic_script() {
        // The #39 shape, inside a sprite.
        let sprite = json!({
            "isStage": false, "name": "Sprite1", "costumes": [], "sounds": [], "lists": {},
            "blocks": {
                "a": {"opcode": "event_whenflagclicked", "next": "b", "topLevel": true},
                "b": {"opcode": "motion_movesteps", "next": "b", "topLevel": false},
            },
        });
        let sprite_bytes = serde_json::to_vec(&sprite).unwrap();
        let bytes = zip_from_entries(&[("sprite.json", sprite_bytes.clone())]);
        let err = Sb3Project::sprite_from_zip_bytes_limited(&bytes, ProjectLimits::default(), true)
            .expect_err("a cyclic sprite script must be rejected");
        assert_eq!(err.to_string(), "Project contains a loop in its scripts.");
    }

    #[test]
    fn sprite_archive_rejects_a_duplicate_sprite_json() {
        let sprite = br#"{"isStage":false,"name":"S","blocks":{}}"#;
        let bytes = zip_from_entries(&[
            ("dir/sprite.json", sprite.to_vec()),
            ("sprite.json", sprite.to_vec()),
        ]);
        let err =
            Sb3Project::sprite_from_zip_bytes_limited(&bytes, ProjectLimits::default(), false)
                .expect_err("a shadowed sprite.json must be rejected");
        assert!(
            err.to_string().contains("more than one sprite.json"),
            "got {err}"
        );
    }

    #[test]
    fn sprite_archive_rejects_an_oversized_svg_costume() {
        // The #51 attachment: a sprite whose costume SVG is larger than the limit.
        let sprite = json!({
            "isStage": false, "name": "Sprite1", "blocks": {}, "lists": {},
            "costumes": [{"name": "c", "dataFormat": "svg", "md5ext": "big.svg"}], "sounds": [],
        });
        let sprite_bytes = serde_json::to_vec(&sprite).unwrap();
        let mut bytes = zip_from_entries(&[
            ("sprite.json", sprite_bytes.clone()),
            ("big.svg", b"<svg/>".to_vec()),
        ]);
        // Patch the central-directory uncompressed size of big.svg past the SVG ceiling.
        let eocd = find_eocd(&bytes).unwrap();
        let entry_count = read_u16_le(&bytes, eocd + 10).unwrap() as usize;
        let mut pos = read_u32_le(&bytes, eocd + 16).unwrap() as usize;
        for _ in 0..entry_count {
            let name_len = read_u16_le(&bytes, pos + 28).unwrap() as usize;
            let extra_len = read_u16_le(&bytes, pos + 30).unwrap() as usize;
            let comment_len = read_u16_le(&bytes, pos + 32).unwrap() as usize;
            let name_start = pos + 46;
            let name = std::str::from_utf8(&bytes[name_start..name_start + name_len]).unwrap();
            if name == "big.svg" {
                let over = (ProjectLimits::default().max_svg_bytes as u32) + 1;
                bytes[pos + 24..pos + 28].copy_from_slice(&over.to_le_bytes());
            }
            pos += 46 + name_len + extra_len + comment_len;
        }
        let err =
            Sb3Project::sprite_from_zip_bytes_limited(&bytes, ProjectLimits::default(), false)
                .expect_err("an oversized SVG costume must be rejected");
        assert!(err.to_string().contains("SVG"), "got {err}");
    }

    #[test]
    fn sprite_archive_accepts_a_normal_sprite() {
        let sprite = json!({
            "isStage": false, "name": "Sprite1", "blocks": {}, "variables": {}, "lists": {},
            "costumes": [{"name": "c", "dataFormat": "svg", "md5ext": "c.svg"}], "sounds": [],
        });
        let sprite_bytes = serde_json::to_vec(&sprite).unwrap();
        let bytes = zip_from_entries(&[
            ("sprite.json", sprite_bytes.clone()),
            (
                "c.svg",
                b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>".to_vec(),
            ),
        ]);
        let parsed =
            Sb3Project::sprite_from_zip_bytes_limited(&bytes, ProjectLimits::default(), true)
                .expect("a normal sprite must be accepted");
        assert_eq!(parsed.project_json["targets"][0]["name"], json!("Sprite1"));
        assert!(parsed.assets.contains_key("c.svg"));
    }
}
