//! Writing of ZIP files, without compression since FLAC files don't get any smaller.

use anyhow::Context;

/// Marks a value as being in the ZIP64 extension instead.
const IN_EXTENSION: u32 = u32::MAX;
/// 1980-01-01, the earliest date there is.
const DATE: u16 = 1 << 5 | 1;
const UTF8_NAMES: u16 = 1 << 11;

/// The files in a ZIP file so far.
#[derive(Default)]
pub struct ZipEntries {
    /// The end of the ZIP file, which lists all files.
    directory: Vec<u8>,
    count: u16,
    /// The size of everything before the directory.
    offset: u64,
}

pub fn crc32(bytes: &[u8]) -> u32 {
    crc32fast::hash(bytes)
}

impl ZipEntries {
    /// Add a file. Returns what to write before its contents.
    pub fn add(&mut self, path: &str, size: usize, crc: u32) -> anyhow::Result<Vec<u8>> {
        let size = u32::try_from(size)
            .ok()
            .filter(|size| *size != IN_EXTENSION)
            .context("A track is too large for a ZIP file")?;
        let path_length = u16::try_from(path.len()).context("A track's path is too long")?;
        // Albums can be larger than 4 GiB, even if tracks can't.
        let (offset, extension) = match u32::try_from(self.offset) {
            Ok(offset) if offset != IN_EXTENSION => (offset, vec![]),
            _ => {
                let mut extension = vec![1, 0, 8, 0];
                extension.extend(self.offset.to_le_bytes());
                (IN_EXTENSION, extension)
            }
        };
        let version: u16 = if extension.is_empty() { 20 } else { 45 };

        // The part that is the same before the file and in the directory:
        let mut common = vec![];
        for value in [version, UTF8_NAMES, 0, 0, DATE] {
            common.extend(value.to_le_bytes());
        }
        for value in [crc, size, size] {
            common.extend(value.to_le_bytes());
        }
        common.extend(path_length.to_le_bytes());

        let mut header = b"PK\x03\x04".to_vec();
        header.extend(&common);
        header.extend(0u16.to_le_bytes()); // extension length
        header.extend(path.as_bytes());

        self.directory.extend(b"PK\x01\x02");
        self.directory.extend(version.to_le_bytes());
        self.directory.extend(&common);
        self.directory
            .extend((extension.len() as u16).to_le_bytes());
        self.directory.extend([0; 10]); // comment length, disk number and attributes
        self.directory.extend(offset.to_le_bytes());
        self.directory.extend(path.as_bytes());
        self.directory.extend(extension);

        self.count += 1;
        self.offset += header.len() as u64 + u64::from(size);
        Ok(header)
    }

    /// Returns what to write after all files.
    pub fn finish(self) -> Vec<u8> {
        let size = self.directory.len() as u64;
        let mut end = self.directory;
        let offset = u32::try_from(self.offset).unwrap_or(IN_EXTENSION);
        if offset == IN_EXTENSION {
            end.extend(b"PK\x06\x06");
            end.extend(44u64.to_le_bytes()); // the size of the rest of this
            end.extend([45, 0, 45, 0]);
            end.extend([0; 8]); // disk numbers
            for value in [self.count.into(), self.count.into(), size, self.offset] {
                end.extend(value.to_le_bytes());
            }
            end.extend(b"PK\x06\x07");
            end.extend([0; 4]);
            end.extend((self.offset + size).to_le_bytes());
            end.extend(1u32.to_le_bytes());
        }
        end.extend(b"PK\x05\x06");
        end.extend([0; 4]); // disk numbers
        end.extend(self.count.to_le_bytes());
        end.extend(self.count.to_le_bytes());
        end.extend((size as u32).to_le_bytes());
        end.extend(offset.to_le_bytes());
        end.extend([0; 2]); // comment length
        end
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn large_offsets_use_the_extension() {
        let mut zip = ZipEntries::default();
        let size = 3 << 30;
        let mut header_sizes = 0;
        for name in ["a", "b", "c"] {
            header_sizes += zip.add(name, size, 0).unwrap().len() as u64;
        }
        let total = 3 * size as u64 + header_sizes;
        let end = zip.finish();
        let third = total - size as u64 - header_sizes / 3;
        let find = |bytes: &[u8]| end.windows(bytes.len()).position(|w| w == bytes);
        assert!(find(&[&[b'c', 1, 0, 8, 0][..], &third.to_le_bytes()].concat()).is_some());
        // The directory's position, and that of the end which mentions it:
        let end64 = find(b"PK\x06\x06").unwrap();
        assert_eq!(end[end64 + 48..][..8], total.to_le_bytes());
        let locator = find(b"PK\x06\x07").unwrap();
        assert_eq!(locator, end64 + 56);
        assert_eq!(
            end[locator + 8..][..8],
            (total + end64 as u64).to_le_bytes()
        );
    }

    #[test]
    fn too_large_files_are_rejected() {
        assert!(
            ZipEntries::default()
                .add("a", u32::MAX as usize, 0)
                .is_err()
        );
    }
}
