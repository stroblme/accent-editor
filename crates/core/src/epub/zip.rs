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
const ZIP64_LOCATOR: u32 = 0x0706_4b50;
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

fn zip64() -> Error {
    Error::Invalid("the ebook uses ZIP64, which accent does not read yet".into())
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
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
        let (disk, cd_disk) = (u16_at(eocd, 4), u16_at(eocd, 6));
        let (here, total) = (u16_at(eocd, 8), u16_at(eocd, 10));
        let (cd_size, cd_offset) = (u64::from(u32_at(eocd, 12)), u64::from(u32_at(eocd, 16)));
        let eocd_at = len - tail_len as u64 + at as u64;
        let locator = at >= 20 && u32_at(&tail, at - 20) == ZIP64_LOCATOR;
        if locator || total == 0xFFFF || cd_size == 0xFFFF_FFFF || cd_offset == 0xFFFF_FFFF {
            return Err(zip64());
        }
        if disk != 0 || cd_disk != 0 || here != total {
            return Err(broken("it spans several disks"));
        }
        if cd_offset + cd_size > eocd_at {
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
            let skip = name_len + usize::from(u16_at(head, 30)) + usize::from(u16_at(head, 32));
            let name = cd
                .get(at + 46..at + 46 + name_len)
                .ok_or_else(|| broken("its central directory is cut short"))?;
            let entry = Entry {
                flags: u16_at(head, 8),
                method: u16_at(head, 10),
                crc: u32_at(head, 16),
                compressed: u64::from(u32_at(head, 20)),
                size: u64::from(u32_at(head, 24)),
                offset: u64::from(u32_at(head, 42)),
            };
            if [entry.compressed, entry.size, entry.offset].contains(&0xFFFF_FFFF) {
                return Err(zip64());
            }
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
