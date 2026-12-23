//! The zip container an ebook is (OCF 3.3 §4.3): its central directory read once, and an entry
//! read by its name, stored or Deflate, each checked against its length and CRC-32.
//!
//! An entry's name is only ever looked up here, never turned into a path. Every read is bounded
//! ([`MAX_ENTRY`], [`MAX_BOOK`]), since a few kilobytes of Deflate inflate to gigabytes.

use std::collections::HashMap;
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::Path;

use crate::{Error, Result};

/// What one entry may inflate to.
pub const MAX_ENTRY: u64 = 64 << 20;
/// What every entry read from one book may come to together.
pub const MAX_BOOK: u64 = 512 << 20;

/// The end of central directory record: its signature and fixed size, which a comment of at
/// most 65,535 bytes follows.
const EOCD: u32 = 0x0605_4b50;
const EOCD_LEN: usize = 22;
/// ZIP64's own end record and the 20-byte locator just before the plain one, which says where it
/// is (APPNOTE 6.3.10 §4.3.14, §4.3.15).
const EOCD64: u32 = 0x0606_4b50;
const EOCD64_LEN: usize = 56;
const LOCATOR: u32 = 0x0706_4b50;
const LOCATOR_LEN: usize = 20;
/// The extra field holding an entry's sizes and offset as 64 bits (§4.5.3).
const EXTRA64: u16 = 1;
const CENTRAL: u32 = 0x0201_4b50;
const LOCAL: u32 = 0x0403_4b50;

/// One file in the archive, as the central directory gives it: the local header's sizes are
/// never read, a streamed entry leaving them zero.
struct Entry {
    method: u16,
    flags: u16,
    crc: u32,
    compressed: u64,
    size: u64,
    offset: u64,
}

pub struct Archive {
    file: File,
    len: u64,
    /// Where the central directory starts, which no entry's data runs into.
    end: u64,
    entries: HashMap<String, Entry>,
    /// What every read so far has come to, against [`MAX_BOOK`].
    read: std::cell::Cell<u64>,
}

fn broken(why: &str) -> Error {
    Error::Invalid(format!("the ebook is not a readable zip file: {why}"))
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from(u32_at(b, at)) | u64::from(u32_at(b, at + 4)) << 32
}

/// The numbers of an entry's ZIP64 extra field, which holds those of its size, its compressed
/// size and its offset that are all ones in the entry itself, in that order.
fn extra64(mut extra: &[u8]) -> impl Iterator<Item = u64> {
    let mut found: &[u8] = &[];
    while extra.len() >= 4 {
        let end = 4 + usize::from(u16_at(extra, 2));
        if u16_at(extra, 0) == EXTRA64 {
            found = extra.get(4..end).unwrap_or_default();
            break;
        }
        extra = extra.get(end..).unwrap_or_default();
    }
    (found.as_chunks::<8>().0.iter()).map(|n| u64::from_le_bytes(*n))
}

impl Archive {
    pub fn open(path: &Path) -> Result<Archive> {
        let file = File::open(path).map_err(|e| Error::io(path.display(), e))?;
        let len = file
            .metadata()
            .map_err(|e| Error::io(path.display(), e))?
            .len();
        if len < EOCD_LEN as u64 {
            return Err(broken("it is shorter than any zip file"));
        }
        let tail_len = len.min((EOCD_LEN + 65_535) as u64) as usize;
        let mut tail = vec![0; tail_len];
        file.read_exact_at(&mut tail, len - tail_len as u64)
            .map_err(|e| Error::io(path.display(), e))?;
        // The last record whose comment ends inside the file: a comment may hold the signature.
        let at = (0..=tail_len.saturating_sub(EOCD_LEN))
            .rev()
            .find(|&at| {
                u32_at(&tail, at) == EOCD
                    && at + EOCD_LEN + usize::from(u16_at(&tail, at + 20)) <= tail_len
            })
            .ok_or_else(|| broken("it has no central directory"))?;
        let eocd = &tail[at..at + EOCD_LEN];
        let (mut disks, mut here) = (
            [u32::from(u16_at(eocd, 4)), u32::from(u16_at(eocd, 6))],
            u64::from(u16_at(eocd, 8)),
        );
        let mut total = u64::from(u16_at(eocd, 10));
        let (mut cd_size, mut cd_offset) =
            (u64::from(u32_at(eocd, 12)), u64::from(u32_at(eocd, 16)));
        let mut end = len - tail_len as u64 + at as u64;
        // A number the plain record has no room for is all ones there and in ZIP64's record.
        if total == 0xFFFF || cd_size == 0xFFFF_FFFF || cd_offset == 0xFFFF_FFFF {
            let locator = (at.checked_sub(LOCATOR_LEN))
                .map(|from| &tail[from..at])
                .filter(|l| u32_at(l, 0) == LOCATOR)
                .ok_or_else(|| broken("its ZIP64 record is missing"))?;
            end = u64_at(locator, 8);
            let mut record = [0; EOCD64_LEN];
            file.read_exact_at(&mut record, end)
                .ok()
                .filter(|()| u32_at(&record, 0) == EOCD64)
                .ok_or_else(|| broken("its ZIP64 record is missing"))?;
            disks = [u32_at(&record, 16), u32_at(&record, 20)];
            (here, total) = (u64_at(&record, 24), u64_at(&record, 32));
            (cd_size, cd_offset) = (u64_at(&record, 40), u64_at(&record, 48));
        }
        if disks != [0, 0] || here != total {
            return Err(broken("it spans several disks"));
        }
        if cd_offset.checked_add(cd_size).is_none_or(|to| to > end) {
            return Err(broken("its central directory runs past its end"));
        }
        let mut cd = vec![0; cd_size as usize];
        file.read_exact_at(&mut cd, cd_offset)
            .map_err(|e| Error::io(path.display(), e))?;
        let mut entries = HashMap::new();
        let mut at = 0;
        for _ in 0..total {
            let head = cd
                .get(at..at + 46)
                .filter(|h| u32_at(h, 0) == CENTRAL)
                .ok_or_else(|| broken("its central directory is cut short"))?;
            let name_len = usize::from(u16_at(head, 28));
            let extra_len = usize::from(u16_at(head, 30));
            let skip = name_len + extra_len + usize::from(u16_at(head, 32));
            let (name, extra) = cd
                .get(at + 46..at + 46 + name_len + extra_len)
                .ok_or_else(|| broken("its central directory is cut short"))?
                .split_at(name_len);
            let mut wide = extra64(extra);
            let mut number = |at: usize| match u32_at(head, at) {
                u32::MAX => (wide.next()).ok_or_else(|| broken("its ZIP64 sizes are missing")),
                n => Ok(u64::from(n)),
            };
            let (size, compressed, offset) = (number(24)?, number(20)?, number(42)?);
            let entry = Entry {
                flags: u16_at(head, 8),
                method: u16_at(head, 10),
                crc: u32_at(head, 16),
                compressed,
                size,
                offset,
            };
            entries.insert(String::from_utf8_lossy(name).into_owned(), entry);
            at += 46 + skip;
        }
        Ok(Archive {
            file,
            len,
            end: cd_offset,
            entries,
            read: std::cell::Cell::new(0),
        })
    }

    /// Whether the archive holds an entry named `name`.
    pub fn has(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }

    /// The bytes of entry `name`, as long as its central directory says and with its CRC-32.
    pub fn read(&self, name: &str) -> Result<Vec<u8>> {
        let entry = (self.entries.get(name))
            .ok_or_else(|| Error::Invalid(format!("the ebook has no {name}")))?;
        let refuse = |why: &str| Error::Invalid(format!("cannot read {name} in the ebook: {why}"));
        if entry.flags & 1 != 0 {
            return Err(refuse("it is encrypted"));
        }
        if entry.size.max(entry.compressed) > MAX_ENTRY {
            return Err(refuse("it is larger than 64 MiB"));
        }
        if self.read.get() + entry.size > MAX_BOOK {
            return Err(refuse("the book inflates to more than 512 MiB"));
        }
        let mut head = [0; 30];
        (self.file.read_exact_at(&mut head, entry.offset))
            .map_err(|e| Error::io(format!("{name} in the ebook"), e))?;
        if u32_at(&head, 0) != LOCAL {
            return Err(refuse("its header is missing"));
        }
        let start = entry.offset + 30 + u64::from(u16_at(&head, 26)) + u64::from(u16_at(&head, 28));
        if start + entry.compressed > self.end.min(self.len) {
            return Err(refuse("it runs past its place in the file"));
        }
        let mut raw = vec![0; entry.compressed as usize];
        (self.file.read_exact_at(&mut raw, start))
            .map_err(|e| Error::io(format!("{name} in the ebook"), e))?;
        let bytes = match entry.method {
            0 => raw,
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(&raw, entry.size as usize)
                .map_err(|_| refuse("its Deflate data is damaged or longer than it says"))?,
            other => return Err(refuse(&format!("it uses compression method {other}"))),
        };
        if bytes.len() as u64 != entry.size || crc32(&bytes) != entry.crc {
            return Err(refuse("its contents do not match its checksum"));
        }
        self.read.set(self.read.get() + entry.size);
        Ok(bytes)
    }
}

/// The CRC-32 zip checks each entry by (ISO 3309, reflected, polynomial 0xEDB88320).
pub(crate) fn crc32(bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut t = [0u32; 256];
        let mut i = 0;
        while i < 256 {
            let mut c = i as u32;
            let mut k = 0;
            while k < 8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
                k += 1;
            }
            t[i] = c;
            i += 1;
        }
        t
    };
    let mut c = u32::MAX;
    for &b in bytes {
        c = TABLE[((c ^ u32::from(b)) & 0xff) as usize] ^ (c >> 8);
    }
    !c
}
