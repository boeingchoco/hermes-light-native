//! Reads single files out of a zip archive in memory. For archives from strangers: every length is checked, nothing is
//! unpacked that was not asked for, and nothing reaches the disk.

use std::collections::HashMap;

pub struct Archive<'a> {
    bytes: &'a [u8],
    files: HashMap<&'a [u8], Place>,
}

#[derive(Clone, Copy)]
struct Place {
    method: u16,
    packed: usize,
    size: usize,
    header: usize,
}

fn u16_at(bytes: &[u8], at: usize) -> Option<usize> {
    bytes.get(at..at.checked_add(2)?).map(|b| usize::from(u16::from_le_bytes([b[0], b[1]])))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<usize> {
    bytes.get(at..at.checked_add(4)?).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
}

impl<'a> Archive<'a> {
    /// `None` when the bytes are not a complete zip archive.
    pub fn open(bytes: &'a [u8]) -> Option<Self> {
        const END: usize = 22;
        // Behind the end there can be a comment of up to 64 KiB.
        let last = bytes.len().checked_sub(END)?;
        let earliest = last.saturating_sub(usize::from(u16::MAX));
        let end = (earliest..=last).rev().find(|at| u32_at(bytes, *at) == Some(0x0605_4b50))?;
        let (count, mut at) = (u16_at(bytes, end + 10)?, u32_at(bytes, end + 16)?);
        let mut files = HashMap::new();
        for _ in 0..count {
            if u32_at(bytes, at)? != 0x0201_4b50 {
                return None;
            }
            let place = Place {
                method: u16_at(bytes, at + 10)? as u16,
                packed: u32_at(bytes, at + 20)?,
                size: u32_at(bytes, at + 24)?,
                header: u32_at(bytes, at + 42)?,
            };
            let name = at + 46..at + 46 + u16_at(bytes, at + 28)?;
            at = name.end + u16_at(bytes, at + 30)? + u16_at(bytes, at + 32)?;
            files.insert(bytes.get(name)?, place);
        }
        Some(Archive { bytes, files })
    }

    pub fn has(&self, name: &str) -> bool {
        self.files.contains_key(name.as_bytes())
    }

    /// The content of a file of at most `limit` bytes. `None` when it is missing, larger or damaged.
    pub fn read(&self, name: &str, limit: usize) -> Option<Vec<u8>> {
        let Place { method, packed, size, header } = *self.files.get(name.as_bytes())?;
        if size > limit || u32_at(self.bytes, header)? != 0x0403_4b50 {
            return None;
        }
        // The names here and in the directory can have different lengths.
        let start = header + 30 + u16_at(self.bytes, header + 26)? + u16_at(self.bytes, header + 28)?;
        let data = self.bytes.get(start..start.checked_add(packed)?)?;
        let content = match method {
            // The size in the directory can be a lie.
            0 if packed == size => data.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(data, size).ok()?,
            _ => return None,
        };
        (content.len() == size).then_some(content)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// An archive of `(name, content, method)`.
    pub fn pack(files: &[(&str, &[u8], u16)]) -> Vec<u8> {
        let (mut out, mut directory) = (Vec::new(), Vec::new());
        for (name, content, method) in files {
            let packed =
                if *method == 0 { content.to_vec() } else { miniz_oxide::deflate::compress_to_vec(content, 6) };
            let header = out.len() as u32;
            let (packed_size, size) = ((packed.len() as u32).to_le_bytes(), (content.len() as u32).to_le_bytes());
            let name_size = (name.len() as u16).to_le_bytes();
            out.extend(0x0403_4b50u32.to_le_bytes());
            out.extend([20, 0, 0, 0]);
            out.extend(method.to_le_bytes());
            out.extend([0; 8]);
            out.extend(packed_size.iter().chain(&size).chain(&name_size).chain(&[0, 0]));
            out.extend(name.as_bytes());
            out.extend(packed);
            directory.extend(0x0201_4b50u32.to_le_bytes());
            directory.extend([20, 0, 20, 0, 0, 0]);
            directory.extend(method.to_le_bytes());
            directory.extend([0; 8]);
            directory.extend(packed_size.iter().chain(&size).chain(&name_size));
            directory.extend([0; 12]);
            directory.extend(header.to_le_bytes());
            directory.extend(name.as_bytes());
        }
        let (count, start) = ((files.len() as u16).to_le_bytes(), (out.len() as u32).to_le_bytes());
        let size = (directory.len() as u32).to_le_bytes();
        out.extend(directory);
        out.extend(0x0605_4b50u32.to_le_bytes());
        out.extend([0; 4]);
        out.extend(count.iter().chain(&count).chain(&size).chain(&start).chain(&[0, 0]));
        out
    }

    #[test]
    fn files_are_read_by_name() {
        let zip = pack(&[("a.txt", b"stored", 0), ("b/c.txt", &[b'x'; 5000], 8)]);
        let archive = Archive::open(&zip).unwrap();
        assert_eq!(archive.read("a.txt", 100).unwrap(), b"stored");
        assert_eq!(archive.read("b/c.txt", 5000).unwrap(), [b'x'; 5000]);
        assert_eq!(archive.read("c.txt", 100), None);
        assert_eq!(archive.read("a.txt", 5), None, "larger than allowed");
        assert_eq!(archive.read("b/c.txt", 4999), None);
        let mut with_comment = zip.clone();
        with_comment.extend([b' '; 300]);
        assert!(Archive::open(&with_comment).unwrap().read("a.txt", 100).is_some());
    }

    #[test]
    fn an_unknown_method_and_a_false_size_are_refused() {
        let mut zip = pack(&[("odd", b"packed with something else", 12), ("bomb", &[0; 100_000], 8)]);
        assert_eq!(Archive::open(&zip).unwrap().read("odd", 1000), None);
        let size = 100_000u32.to_le_bytes();
        for at in 0..zip.len() - 4 {
            if zip[at..at + 4] == size {
                zip[at..at + 4].copy_from_slice(&10u32.to_le_bytes());
            }
        }
        assert_eq!(Archive::open(&zip).unwrap().read("bomb", 1000), None, "it says that it holds ten bytes");
    }

    /// `at` finds the entry `name` in the directory, `size` is what it says about the unpacked file.
    pub fn lie_about_size(zip: &mut [u8], name: &str, size: u32) {
        let start = u32_at(zip, zip.len() - 6).unwrap();
        let at = start + zip[start..].windows(name.len()).position(|part| part == name.as_bytes()).unwrap() - 46;
        zip[at + 24..at + 28].copy_from_slice(&size.to_le_bytes());
    }

    #[test]
    fn a_stored_file_has_to_have_the_size_it_tells() {
        let mut zip = pack(&[("a.txt", &[b'x'; 5000], 0)]);
        lie_about_size(&mut zip, "a.txt", 10);
        assert_eq!(Archive::open(&zip).unwrap().read("a.txt", 100), None);
        lie_about_size(&mut zip, "a.txt", 5000);
        assert!(Archive::open(&zip).unwrap().read("a.txt", 5000).is_some());
    }

    #[test]
    fn a_damaged_archive_never_panics() {
        let zip = pack(&[("a.txt", b"some words", 0), ("b.txt", &[b'y'; 300], 8)]);
        for cut in 0..zip.len() {
            if let Some(archive) = Archive::open(&zip[..cut]) {
                archive.read("a.txt", 1000);
            }
        }
        for at in 0..zip.len() {
            for value in [0, 1, 0x7f, 0xff] {
                let mut zip = zip.clone();
                zip[at] = value;
                if let Some(archive) = Archive::open(&zip) {
                    archive.read("a.txt", 1000);
                    archive.read("b.txt", 1000);
                }
            }
        }
    }
}
