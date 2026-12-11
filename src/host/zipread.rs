//! A minimal zip reader for MP3+G karaoke zips (a `.cdg` and its audio):
//! lists entries from the central directory and extracts one, stored or
//! deflated. Zip64 and encrypted entries (never seen in karaoke zips) are
//! reported as errors.

use std::fs;
use std::io::{Error, ErrorKind, Read, Seek, SeekFrom};
use std::path::Path;

/// Biggest entry we'll extract (a karaoke song's audio is ~10 MB).
const MAX_ENTRY: u64 = 512 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZipEntry {
    pub name: String,
    method: u16,
    flags: u16,
    compressed: u64,
    size: u64,
    local_offset: u64,
}

fn bad(m: &str) -> Error {
    Error::new(ErrorKind::InvalidData, m.to_string())
}

fn rd16(b: &[u8], o: usize) -> u64 {
    u16::from_le_bytes([b[o], b[o + 1]]) as u64
}

fn rd32(b: &[u8], o: usize) -> u64 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) as u64
}

/// The entries listed in a zip's central directory.
pub fn entries(path: &Path) -> std::io::Result<Vec<ZipEntry>> {
    let mut f = fs::File::open(path)?;
    let len = f.metadata()?.len();
    // End-of-central-directory record: 22 bytes + up to 64 KB comment.
    let tail_len = len.min(22 + 65_535);
    f.seek(SeekFrom::Start(len - tail_len))?;
    let mut tail = vec![0u8; tail_len as usize];
    f.read_exact(&mut tail)?;
    let eocd = (0..tail.len().saturating_sub(21))
        .rev()
        .find(|&i| tail[i..i + 4] == [0x50, 0x4b, 0x05, 0x06])
        .ok_or_else(|| bad("not a zip file"))?;
    let count = rd16(&tail, eocd + 10) as usize;
    let cd_size = rd32(&tail, eocd + 12);
    let cd_offset = rd32(&tail, eocd + 16);
    if cd_offset == 0xFFFF_FFFF || cd_size == 0xFFFF_FFFF || count == 0xFFFF {
        return Err(bad("zip64 not supported"));
    }
    if cd_offset + cd_size > len || cd_size > 16 * 1024 * 1024 {
        return Err(bad("corrupt zip directory"));
    }
    f.seek(SeekFrom::Start(cd_offset))?;
    let mut cd = vec![0u8; cd_size as usize];
    f.read_exact(&mut cd)?;
    let mut out = Vec::with_capacity(count);
    let mut o = 0;
    for _ in 0..count {
        if o + 46 > cd.len() || cd[o..o + 4] != [0x50, 0x4b, 0x01, 0x02] {
            return Err(bad("corrupt zip directory entry"));
        }
        let n = rd16(&cd, o + 28) as usize;
        let extra = rd16(&cd, o + 30) as usize;
        let comment = rd16(&cd, o + 32) as usize;
        let start = o + 46;
        if start + n > cd.len() {
            return Err(bad("corrupt zip directory entry"));
        }
        out.push(ZipEntry {
            name: String::from_utf8_lossy(&cd[start..start + n]).to_string(),
            flags: rd16(&cd, o + 8) as u16,
            method: rd16(&cd, o + 10) as u16,
            compressed: rd32(&cd, o + 20),
            size: rd32(&cd, o + 24),
            local_offset: rd32(&cd, o + 42),
        });
        o = start + n + extra + comment;
    }
    Ok(out)
}

/// Extracts one entry's bytes.
pub fn read(path: &Path, e: &ZipEntry) -> std::io::Result<Vec<u8>> {
    if e.flags & 1 != 0 {
        return Err(bad("encrypted zip entries aren't supported"));
    }
    if e.size > MAX_ENTRY || e.compressed > MAX_ENTRY {
        return Err(bad("zip entry too big"));
    }
    let mut f = fs::File::open(path)?;
    f.seek(SeekFrom::Start(e.local_offset))?;
    let mut head = [0u8; 30];
    f.read_exact(&mut head)?;
    if head[..4] != [0x50, 0x4b, 0x03, 0x04] {
        return Err(bad("corrupt zip entry"));
    }
    let skip = rd16(&head, 26) + rd16(&head, 28);
    f.seek(SeekFrom::Current(skip as i64))?;
    let mut raw = vec![0u8; e.compressed as usize];
    f.read_exact(&mut raw)?;
    let data = match e.method {
        0 => raw,
        8 => {
            let mut out = Vec::with_capacity(e.size as usize);
            flate2::read::DeflateDecoder::new(&raw[..])
                .take(MAX_ENTRY)
                .read_to_end(&mut out)?;
            out
        }
        m => return Err(bad(&format!("zip compression method {m} isn't supported"))),
    };
    if data.len() as u64 != e.size {
        return Err(bad("zip entry size doesn't match"));
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::library::tests::TempDir;
    use std::io::Write;

    #[test]
    fn reads_stored_entries() {
        let d = TempDir::new("zip-stored");
        let p = d.0.join("s.zip");
        crate::zipfile::write_zip(&p, &[("a.cdg", &b"CDG BYTES"[..]), ("a.mp3", &b"MP3"[..])])
            .unwrap();
        let es = entries(&p).unwrap();
        assert_eq!(
            es.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["a.cdg", "a.mp3"]
        );
        assert_eq!(read(&p, &es[0]).unwrap(), b"CDG BYTES");
        assert_eq!(read(&p, &es[1]).unwrap(), b"MP3");
    }

    /// A deflated entry, built by hand (our own writer only stores).
    #[test]
    fn reads_deflated_entries() {
        let d = TempDir::new("zip-deflate");
        let p = d.0.join("d.zip");
        let data: Vec<u8> = (0..20_000u32).map(|i| (i % 7) as u8).collect();
        let mut enc =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(&data).unwrap();
        let comp = enc.finish().unwrap();
        let name = b"song.mp3";
        let crc = 0u32; // not checked
        let mut z = Vec::new();
        // local header
        z.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04, 20, 0, 0, 0, 8, 0, 0, 0, 0, 0]);
        z.extend_from_slice(&crc.to_le_bytes());
        z.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        z.extend_from_slice(&(data.len() as u32).to_le_bytes());
        z.extend_from_slice(&(name.len() as u16).to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
        z.extend_from_slice(name);
        z.extend_from_slice(&comp);
        let cd_start = z.len();
        // central directory
        z.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02, 20, 0, 20, 0, 0, 0, 8, 0, 0, 0, 0, 0]);
        z.extend_from_slice(&crc.to_le_bytes());
        z.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        z.extend_from_slice(&(data.len() as u32).to_le_bytes());
        z.extend_from_slice(&(name.len() as u16).to_le_bytes());
        z.extend_from_slice(&[0; 12]); // extra, comment, disk, attrs
        z.extend_from_slice(&0u32.to_le_bytes()); // local header offset
        z.extend_from_slice(name);
        let cd_len = z.len() - cd_start;
        z.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0, 1, 0, 1, 0]);
        z.extend_from_slice(&(cd_len as u32).to_le_bytes());
        z.extend_from_slice(&(cd_start as u32).to_le_bytes());
        z.extend_from_slice(&[0, 0]);
        std::fs::write(&p, z).unwrap();
        let es = entries(&p).unwrap();
        assert_eq!(read(&p, &es[0]).unwrap(), data);
    }

    #[test]
    fn garbage_is_an_error_not_a_panic() {
        let d = TempDir::new("zip-bad");
        let p = d.file("x.zip", &[0x50, 0x4b, 0x05, 0x06, 1, 2, 3]);
        assert!(entries(&p).is_err());
        let p = d.file("y.zip", b"hello");
        assert!(entries(&p).is_err());
    }
}
