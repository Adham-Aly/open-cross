//! An entry's packed data as one stream, across the volumes it is split over, decrypted if need be.

use std::io::{self, Read, Seek, SeekFrom};

use crate::crypto::Cipher;
use crate::entry::Segment;

/// Reads the segments of one entry in order, seeking into each volume as needed. Ends (returns
/// 0) after the last byte of the last segment; a volume that ends early is an error.
pub(crate) struct Packed<'a, R> {
    volumes: &'a mut [R],
    segments: &'a [Segment],
    next: usize,
    current: usize,
    /// Of the current segment.
    left: u64,
    /// Of all, as `read` gives them.
    total_left: u64,
    decrypted: Option<Decrypted>,
}

struct Decrypted {
    cipher: Cipher,
    buffer: Vec<u8>,
    position: usize,
}

impl<'a, R: Read + Seek> Packed<'a, R> {
    pub(crate) fn new(
        volumes: &'a mut [R],
        segments: &'a [Segment],
        cipher: Option<Cipher>,
    ) -> Self {
        let total_left = segments
            .iter()
            .fold(0u64, |a, s| a.saturating_add(s.length));
        Self {
            volumes,
            segments,
            next: 0,
            current: 0,
            left: 0,
            total_left,
            decrypted: cipher.map(|cipher| Decrypted {
                cipher,
                buffer: Vec::new(),
                position: 0,
            }),
        }
    }

    /// Packed bytes not read yet.
    pub(crate) fn remaining(&self) -> u64 {
        self.total_left
    }

    /// As it is in the archive.
    fn read_raw(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.left == 0 {
            let Some(seg) = self.segments.get(self.next) else {
                return Ok(0);
            };
            self.next += 1;
            if seg.length == 0 {
                continue;
            }
            self.current = seg.volume as usize;
            let vol = self
                .volumes
                .get_mut(self.current)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing volume"))?;
            vol.seek(SeekFrom::Start(seg.offset))?;
            self.left = seg.length;
        }
        let want = buf
            .len()
            .min(usize::try_from(self.left).unwrap_or(usize::MAX));
        let n = self.volumes[self.current].read(&mut buf[..want])?;
        if n == 0 && want > 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "a volume ends inside an entry's data",
            ));
        }
        self.left -= n as u64;
        Ok(n)
    }

    fn fill(&mut self, decrypted: &mut Decrypted) -> io::Result<()> {
        const SIZE: u64 = 64 << 10;
        // A length that is no whole number of blocks is damage, which the checksum shows.
        let size = self.total_left.min(SIZE) as usize;
        decrypted.buffer.resize(size, 0);
        decrypted.position = 0;
        let mut filled = 0;
        while filled < size {
            match self.read_raw(&mut decrypted.buffer[filled..]) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => filled += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        decrypted.cipher.decrypt(&mut decrypted.buffer);
        Ok(())
    }
}

impl<R: Read + Seek> Read for Packed<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.total_left == 0 {
            return Ok(0);
        }
        let n = match self.decrypted.take() {
            None => self.read_raw(buf)?,
            Some(mut decrypted) => {
                if decrypted.position == decrypted.buffer.len() {
                    self.fill(&mut decrypted)?;
                }
                let there = &decrypted.buffer[decrypted.position..];
                let n = there.len().min(buf.len());
                buf[..n].copy_from_slice(&there[..n]);
                decrypted.position += n;
                self.decrypted = Some(decrypted);
                n
            }
        };
        self.total_left -= n as u64;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn joins_segments_over_volumes() {
        let mut vols = vec![
            Cursor::new(b"..ABC....".to_vec()),
            Cursor::new(b"DE......F".to_vec()),
        ];
        let segs = [
            Segment {
                volume: 0,
                offset: 2,
                length: 3,
            },
            Segment {
                volume: 0,
                offset: 0,
                length: 0,
            },
            Segment {
                volume: 1,
                offset: 0,
                length: 2,
            },
            Segment {
                volume: 1,
                offset: 8,
                length: 1,
            },
        ];
        let mut p = Packed::new(&mut vols, &segs, None);
        assert_eq!(p.remaining(), 6);
        let mut out = Vec::new();
        p.read_to_end(&mut out).unwrap();
        assert_eq!(out, b"ABCDEF");
        assert_eq!(p.remaining(), 0);
    }

    #[test]
    fn a_volume_that_ends_early_is_an_error() {
        let mut vols = vec![Cursor::new(b"AB".to_vec())];
        let segs = [Segment {
            volume: 0,
            offset: 0,
            length: 5,
        }];
        let mut out = Vec::new();
        let e = Packed::new(&mut vols, &segs, None)
            .read_to_end(&mut out)
            .unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::UnexpectedEof);
    }
}
