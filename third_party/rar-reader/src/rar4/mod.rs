// Ported from libarchive's archive_read_support_format_rar.c (libarchive 3.8.11):
// read_data_compressed, parse_codes, expand, the LZSS window functions, the PPMd glue, and the
// filter functions (read_filter, parse_filter, run_filters, compile_program, the memory bit
// reader and execute_filter_*).
//
// Copyright (c) 2003-2007 Tim Kientzle
// Copyright (c) 2011 Andres Mejia
// Copyright (c) 2026 Josh Lambert
// All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY THE AUTHOR(S) ``AS IS'' AND ANY EXPRESS OR
// IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES
// OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED.
// IN NO EVENT SHALL THE AUTHOR(S) BE LIABLE FOR ANY DIRECT, INDIRECT,
// INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT
// NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
// DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
// THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF
// THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

//! The RAR 2.9 to 4.x decoder: LZSS with Huffman tables, PPMd blocks, and the standard filters. RAR 2.0 to 2.6 is in `old`.

pub(crate) mod filters;
pub(crate) mod header;
pub(crate) mod huffman;
pub(crate) mod old;

use std::io::Read;

use crate::archive::Sink;
use crate::bits::BitReader;
use crate::ppmd7::{ByteIn, Ppmd7, RangeDecoder};
use crate::{Error, LimitKind, Limits, Result};
use filters::Filters;
use huffman::HuffmanCode;

const DICTIONARY_MAX_SIZE: u32 = 0x40_0000;
/// More bytes than one symbol can stand for.
const LONGEST_MATCH: u32 = 300;

const MAINCODE_SIZE: usize = 299;
const OFFSETCODE_SIZE: usize = 60;
const LOWOFFSETCODE_SIZE: usize = 17;
const LENGTHCODE_SIZE: usize = 28;
const HUFFMAN_TABLE_SIZE: usize =
    MAINCODE_SIZE + OFFSETCODE_SIZE + LOWOFFSETCODE_SIZE + LENGTHCODE_SIZE;
const MAX_SYMBOL_LENGTH: u8 = 0xF;
const MAX_SYMBOLS: usize = 20;

const LENGTHBASES: [u8; 28] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 12, 14, 16, 20, 24, 28, 32, 40, 48, 56, 64, 80, 96, 112, 128,
    160, 192, 224,
];
const LENGTHBITS: [u8; 28] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5,
];
const OFFSETBASES: [u32; 60] = [
    0, 1, 2, 3, 4, 6, 8, 12, 16, 24, 32, 48, 64, 96, 128, 192, 256, 384, 512, 768, 1024, 1536,
    2048, 3072, 4096, 6144, 8192, 12288, 16384, 24576, 32768, 49152, 65536, 98304, 131072, 196608,
    262144, 327680, 393216, 458752, 524288, 589824, 655360, 720896, 786432, 851968, 917504, 983040,
    1048576, 1310720, 1572864, 1835008, 2097152, 2359296, 2621440, 2883584, 3145728, 3407872,
    3670016, 3932160,
];
const OFFSETBITS: [u8; 60] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13, 14, 14, 15, 15, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 18, 18, 18, 18, 18,
    18, 18, 18, 18, 18, 18, 18,
];
const SHORTBASES: [u8; 8] = [0, 4, 8, 16, 32, 64, 128, 192];
const SHORTBITS: [u8; 8] = [2, 2, 3, 4, 5, 6, 6, 6];

/// Find last bit set.
fn rar_fls(mut word: u32) -> u32 {
    word |= word >> 1;
    word |= word >> 2;
    word |= word >> 4;
    word |= word >> 8;
    word |= word >> 16;
    word - (word >> 1)
}

/// The LZSS window: a power-of-two ring with a 64-bit position.
pub(crate) struct Lzss {
    pub(crate) window: Vec<u8>,
    pub(crate) mask: usize,
    pub(crate) position: u64,
}

impl Lzss {
    /// `size` is a power of two.
    pub(crate) fn new(size: u32, limits: &Limits) -> Result<Self> {
        if u64::from(size) > limits.max_memory {
            return Err(Error::Limit(LimitKind::Memory));
        }
        Ok(Self {
            window: vec![0; size as usize],
            mask: size as usize - 1,
            position: 0,
        })
    }

    pub(crate) fn size(&self) -> usize {
        self.mask + 1
    }

    #[inline]
    pub(crate) fn emit_literal(&mut self, literal: u8) {
        if let Some(b) = self.window.get_mut(self.position as usize & self.mask) {
            *b = literal;
        }
        self.position += 1;
    }

    pub(crate) fn emit_match(&mut self, offset: u32, length: u32) {
        let size = self.size();
        if self.window.len() != size || size == 0 {
            self.position += u64::from(length);
            return;
        }
        let mut dst = self.position as usize & self.mask;
        let mut src = dst.wrapping_sub(offset as usize) & self.mask;
        let mut remaining = length as usize;
        while remaining > 0 {
            let l = remaining.min(size - dst.max(src));
            if dst + l <= src || src + l <= dst {
                self.window.copy_within(src..src + l, dst);
            } else {
                for k in 0..l {
                    self.window[dst + k] = self.window[src + k];
                }
            }
            remaining -= l;
            dst = (dst + l) & self.mask;
            src = (src + l) & self.mask;
        }
        self.position += u64::from(length);
    }

    /// Writes `length` bytes from position `start` out.
    pub(crate) fn put(&self, start: u64, length: u64, sink: &mut Sink<'_>) -> Result<()> {
        if length > self.size() as u64 {
            return Err(Error::Corrupt("bad RAR file data"));
        }
        let start = start as usize & self.mask;
        let length = length as usize;
        let first = length.min(self.size() - start);
        sink.put(&self.window[start..start + first])?;
        sink.put(&self.window[..length - first])
    }

    /// Copies `length` bytes from position `startpos` (copy_from_lzss_window).
    pub(crate) fn copy_out(&self, dst: &mut [u8], startpos: u64, length: usize) -> Result<()> {
        let size = self.size();
        if length > size || length > dst.len() || self.window.len() != size {
            return Err(Error::Corrupt("bad RAR file data"));
        }
        let off = startpos as usize & self.mask;
        let first = size - off;
        if first < length {
            dst[..first].copy_from_slice(&self.window[off..]);
            dst[first..length].copy_from_slice(&self.window[..length - first]);
        } else {
            dst[..length].copy_from_slice(&self.window[off..off + length]);
        }
        Ok(())
    }
}

/// Feeds the PPMd range decoder 8 bits at a time from the bit reader (libarchive's ppmd_read).
struct PpmdIn<'r, 'a> {
    br: &'r mut BitReader<'a>,
    truncated: bool,
}

impl ByteIn for PpmdIn<'_, '_> {
    fn read_byte(&mut self) -> u8 {
        match self.br.take(8) {
            Some(b) => b as u8,
            None => {
                self.truncated = true;
                0
            }
        }
    }
}

/// The decoder of RAR 2.9 to 4.x. Its window, tables and models last across the files of a solid stream.
pub(crate) struct Decoder {
    max_memory: u64,
    /// Where the current file starts and ends in the stream, as `offset` and the window count.
    file_start: u64,
    file_end: u64,
    /// Up to here everything is written out.
    offset: u64,
    dictionary_size: u32,
    lzss: Lzss,
    maincode: HuffmanCode,
    offsetcode: HuffmanCode,
    lowoffsetcode: HuffmanCode,
    lengthcode: HuffmanCode,
    lengthtable: [u8; HUFFMAN_TABLE_SIZE],
    lastlength: u32,
    lastoffset: u32,
    oldoffset: [u32; 4],
    lastlowoffset: u32,
    numlowoffsetrepeats: u32,
    start_new_table: bool,
    is_ppmd_block: bool,
    /// The mark at the end of the current file has been read.
    file_ended: bool,
    ppmd_escape: u32,
    ppmd: Option<Ppmd7>,
    pending_init_esc: Option<u32>,
    rc: RangeDecoder,
    filters: Filters,
}

/// The window for one file, or for the files of a solid stream.
pub(crate) fn window_size(unp_size: u64, solid: bool) -> u32 {
    if solid || unp_size >= u64::from(DICTIONARY_MAX_SIZE) {
        DICTIONARY_MAX_SIZE
    } else {
        rar_fls((unp_size as u32).max(1)) << 1
    }
}

impl Decoder {
    pub(crate) fn new(window: u32, limits: &Limits) -> Result<Self> {
        Ok(Self {
            max_memory: limits.max_memory,
            file_start: 0,
            file_end: 0,
            offset: 0,
            dictionary_size: window,
            lzss: Lzss::new(window, limits)?,
            maincode: HuffmanCode::default(),
            offsetcode: HuffmanCode::default(),
            lowoffsetcode: HuffmanCode::default(),
            lengthcode: HuffmanCode::default(),
            lengthtable: [0; HUFFMAN_TABLE_SIZE],
            lastlength: 0,
            lastoffset: 0,
            oldoffset: [0; 4],
            lastlowoffset: 0,
            numlowoffsetrepeats: 0,
            start_new_table: true,
            is_ppmd_block: false,
            file_ended: true,
            ppmd_escape: 2,
            ppmd: None,
            pending_init_esc: None,
            rc: RangeDecoder::new(),
            filters: Filters::new(),
        })
    }

    /// Decodes the next file of the stream, `unp_size` bytes. With `more` another file continues the stream, so that this
    /// one is read up to the mark at its end, which tells how the next one begins.
    pub(crate) fn decode_file(
        &mut self,
        input: &mut dyn Read,
        unp_size: u64,
        more: bool,
        sink: &mut Sink<'_>,
    ) -> Result<()> {
        if !self.file_ended {
            return Err(Error::Corrupt(
                "the file before in the solid stream has no end",
            ));
        }
        self.offset = self.lzss.position;
        self.file_start = self.offset;
        self.file_end = self
            .offset
            .checked_add(unp_size)
            .ok_or(Error::Corrupt("invalid sizes specified"))?;
        self.file_ended = false;
        self.filters.start_file(self.offset);
        let mut run = Run {
            d: self,
            br: BitReader::new(input),
        };
        let mut r = run.run(sink);
        if r.is_ok() && more && sink.written() == unp_size {
            // What is wrong here does not concern this file, which is complete. The next one says so.
            let _ = run.finish_file();
        }
        if let Some(e) = run.br.error.take() {
            // A volume that ends inside the packed data is a truncated archive, not an I/O fault.
            r = r.and(Err(Error::from(e)));
        }
        r
    }
}

/// The decoder at work on one file.
struct Run<'d, 'a> {
    d: &'d mut Decoder,
    br: BitReader<'a>,
}

impl Run<'_, '_> {
    /// Writes window bytes `[offset, offset + n)` out, never past the declared size.
    fn emit_window(&mut self, n: u64, sink: &mut Sink<'_>) -> Result<()> {
        let want = n.min(self.d.file_end.saturating_sub(self.d.offset));
        self.d.lzss.put(self.d.offset, want, sink)?;
        self.d.offset += n;
        Ok(())
    }

    /// The loop of read_data_compressed, writing to `sink` instead of returning buffers.
    pub(crate) fn run(&mut self, sink: &mut Sink<'_>) -> Result<()> {
        loop {
            if self.d.filters.bytes_ready > 0 {
                let n = self.d.filters.bytes_ready;
                let want = (n as u64).min(self.d.file_end.saturating_sub(self.d.offset)) as usize;
                let start = self.d.filters.bytes_start;
                let out = self
                    .d
                    .filters
                    .vm
                    .get(start..start + want)
                    .ok_or(Error::Corrupt("bad RAR file data"))?;
                sink.put(out)?;
                self.d.offset += n as u64;
                self.d.filters.bytes_ready = 0;
                continue;
            }

            if self.d.offset >= self.d.file_end {
                return Ok(());
            }

            if self.d.filters.lastend == self.d.filters.filterstart {
                self.run_filters()?;
                continue;
            }

            let start = self.d.offset;
            let mut end = start + u64::from(self.d.dictionary_size);
            // Do not overwrite unwritten data at 'start': keep room for the longest match when the
            // window allows it.
            if self.d.dictionary_size > LONGEST_MATCH {
                end -= u64::from(LONGEST_MATCH);
            }
            // Never decode past the declared size (libarchive relies on the stream's end
            // marker; stopping here gives the same bytes for every stream it reads).
            end = end.min(self.d.file_end);
            self.expand(&mut end)?;
            let n = end - start;
            self.d.filters.lastend = end;
            if n == 0 && self.d.filters.lastend != self.d.filters.filterstart {
                if self.d.file_ended {
                    // Fewer bytes than declared, which the sink reports.
                    return Ok(());
                }
                // Broken RAR files cause this case.
                return Err(Error::Corrupt("internal error extracting RAR file"));
            }
            self.emit_window(n, sink)?;
        }
    }

    /// Reads on to the mark at the end of a file whose data is complete.
    fn finish_file(&mut self) -> Result<()> {
        let end = self.d.lzss.position;
        while !self.d.file_ended {
            let mut open = u64::MAX;
            self.step(&mut open)?;
            if self.d.lzss.position != end {
                return Err(Error::Corrupt("uncompressed data exceeds declared size"));
            }
        }
        Ok(())
    }

    fn ppmd_symbol(&mut self) -> Result<u32> {
        let Some(ppmd) = self.d.ppmd.as_mut() else {
            return Err(Error::Corrupt("invalid PPMd sequence"));
        };
        let mut input = PpmdIn {
            br: &mut self.br,
            truncated: false,
        };
        let sym = ppmd.decode_symbol(&mut self.d.rc, &mut input);
        if input.truncated {
            return Err(Error::Truncated);
        }
        u32::try_from(sym).map_err(|_| Error::Corrupt("invalid symbol"))
    }

    fn take(&mut self, n: u32) -> Result<u32> {
        self.br.take(n).ok_or(Error::Truncated)
    }

    fn read_code(code: &mut HuffmanCode, br: &mut BitReader<'_>) -> Result<u32> {
        code.read_symbol(br)?.ok_or(Error::Truncated)
    }

    fn parse_codes(&mut self) -> Result<()> {
        self.d.maincode = HuffmanCode::default();
        self.d.offsetcode = HuffmanCode::default();
        self.d.lowoffsetcode = HuffmanCode::default();
        self.d.lengthcode = HuffmanCode::default();

        // Skip to the next byte.
        self.br.consume_unaligned_bits();

        // PPMd block flag.
        self.d.is_ppmd_block = self.take(1)? != 0;
        if self.d.is_ppmd_block {
            let ppmd_flags = self.take(7)?;
            // Memory is allocated in MB.
            let model_size = if ppmd_flags & 0x20 != 0 {
                (self.take(8)? + 1) << 20
            } else {
                0
            };
            if ppmd_flags & 0x40 != 0 {
                let esc = self.take(8)?;
                self.d.ppmd_escape = esc;
                self.d.pending_init_esc = Some(esc);
            } else {
                self.d.ppmd_escape = 2;
            }
            if ppmd_flags & 0x20 != 0 {
                let mut maxorder = (ppmd_flags & 0x1F) + 1;
                if maxorder > 16 {
                    maxorder = 16 + (maxorder - 16) * 3;
                }
                if maxorder == 1 {
                    return Err(Error::Truncated);
                }
                // Free the old model before making the new one. In libarchive the model
                // structure is reused, so InitEsc carries over unless the flags set it.
                let carried_esc = self.d.ppmd.as_ref().map_or(0, Ppmd7::init_esc);
                self.d.ppmd = None;
                let need = u64::from(model_size) + self.d.lzss.window.len() as u64;
                if need > self.d.max_memory {
                    return Err(Error::Limit(LimitKind::Memory));
                }
                let mut model = Ppmd7::new(model_size).ok_or(Error::Limit(LimitKind::Memory))?;
                let mut input = PpmdIn {
                    br: &mut self.br,
                    truncated: false,
                };
                if !self.d.rc.init(&mut input) || input.truncated {
                    return Err(Error::Corrupt("unable to initialize PPMd range decoder"));
                }
                model.init(maxorder);
                model.set_init_esc(carried_esc);
                self.d.ppmd = Some(model);
            } else {
                if self.d.ppmd.is_none() {
                    return Err(Error::Corrupt("invalid PPMd sequence"));
                }
                let mut input = PpmdIn {
                    br: &mut self.br,
                    truncated: false,
                };
                if !self.d.rc.init(&mut input) || input.truncated {
                    return Err(Error::Corrupt("unable to initialize PPMd range decoder"));
                }
            }
            if let (Some(esc), Some(model)) = (self.d.pending_init_esc.take(), self.d.ppmd.as_mut())
            {
                model.set_init_esc(esc);
            }
        } else {
            // Low-distance repeat state belongs to the current LZ table and must not be reused
            // after starting a new table.
            self.d.lastlowoffset = 0;
            self.d.numlowoffsetrepeats = 0;

            // Keep existing table flag.
            if self.take(1)? == 0 {
                self.d.lengthtable = [0; HUFFMAN_TABLE_SIZE];
            }

            let mut bitlengths = [0u8; MAX_SYMBOLS];
            let mut i = 0;
            while i < MAX_SYMBOLS {
                bitlengths[i] = self.take(4)? as u8;
                i += 1;
                if bitlengths[i - 1] == 0xF {
                    let zerocount = self.take(4)? as usize;
                    if zerocount != 0 {
                        i -= 1;
                        let mut j = 0;
                        while j < zerocount + 2 && i < MAX_SYMBOLS {
                            bitlengths[i] = 0;
                            i += 1;
                            j += 1;
                        }
                    }
                }
            }

            let mut precode = HuffmanCode::create(&bitlengths, MAX_SYMBOL_LENGTH)?;
            let mut i = 0;
            while i < HUFFMAN_TABLE_SIZE {
                let val = Self::read_code(&mut precode, &mut self.br)?;
                if val < 16 {
                    self.d.lengthtable[i] = (self.d.lengthtable[i] + val as u8) & 0xF;
                    i += 1;
                } else if val < 18 {
                    if i == 0 {
                        return Err(Error::Corrupt("internal error extracting RAR file"));
                    }
                    let n = if val == 16 {
                        self.take(3)? + 3
                    } else {
                        self.take(7)? + 11
                    };
                    let mut j = 0;
                    while j < n && i < HUFFMAN_TABLE_SIZE {
                        self.d.lengthtable[i] = self.d.lengthtable[i - 1];
                        i += 1;
                        j += 1;
                    }
                } else {
                    let n = if val == 18 {
                        self.take(3)? + 3
                    } else {
                        self.take(7)? + 11
                    };
                    let mut j = 0;
                    while j < n && i < HUFFMAN_TABLE_SIZE {
                        self.d.lengthtable[i] = 0;
                        i += 1;
                        j += 1;
                    }
                }
            }

            let t = &self.d.lengthtable;
            self.d.maincode = HuffmanCode::create(&t[..MAINCODE_SIZE], MAX_SYMBOL_LENGTH)?;
            let t = &t[MAINCODE_SIZE..];
            self.d.offsetcode = HuffmanCode::create(&t[..OFFSETCODE_SIZE], MAX_SYMBOL_LENGTH)?;
            let t = &t[OFFSETCODE_SIZE..];
            self.d.lowoffsetcode =
                HuffmanCode::create(&t[..LOWOFFSETCODE_SIZE], MAX_SYMBOL_LENGTH)?;
            let t = &t[LOWOFFSETCODE_SIZE..];
            self.d.lengthcode = HuffmanCode::create(&t[..LENGTHCODE_SIZE], MAX_SYMBOL_LENGTH)?;
        }

        self.d.start_new_table = false;
        Ok(())
    }

    /// Decodes until `end`, which moves to the front when a filter begins or the file ends before.
    fn expand(&mut self, end: &mut u64) -> Result<()> {
        *end = (*end).min(self.d.filters.filterstart);
        while self.d.lzss.position < *end {
            if self.d.file_ended {
                *end = self.d.lzss.position;
                break;
            }
            self.step(end)?;
        }
        Ok(())
    }

    /// Reads one symbol and does what it says.
    fn step(&mut self, end: &mut u64) -> Result<()> {
        if self.d.start_new_table {
            self.parse_codes()?;
        }
        if self.d.is_ppmd_block {
            return self.ppmd_step(end);
        }
        let symbol = Self::read_code(&mut self.d.maincode, &mut self.br)?;
        let (offs, len): (u32, u32);
        if symbol < 256 {
            self.d.lzss.emit_literal(symbol as u8);
            return Ok(());
        } else if symbol == 256 {
            self.d.file_ended = self.take(1)? == 0;
            self.d.start_new_table = !self.d.file_ended || self.take(1)? != 0;
            return Ok(());
        } else if symbol == 257 {
            return self.read_filter(end);
        } else if symbol == 258 {
            if self.d.lastlength == 0 {
                return Ok(());
            }
            offs = self.d.lastoffset;
            len = self.d.lastlength;
        } else if symbol <= 262 {
            let offsindex = (symbol - 259) as usize;
            offs = self.d.oldoffset[offsindex];
            let lensymbol = Self::read_code(&mut self.d.lengthcode, &mut self.br)? as usize;
            if lensymbol >= LENGTHBASES.len() {
                return Err(Error::Corrupt("bad RAR file data"));
            }
            let mut l = u32::from(LENGTHBASES[lensymbol]) + 2;
            let lb = u32::from(LENGTHBITS[lensymbol]);
            if lb > 0 {
                l += self.take(lb)?;
            }
            len = l;
            for i in (1..=offsindex).rev() {
                self.d.oldoffset[i] = self.d.oldoffset[i - 1];
            }
            self.d.oldoffset[0] = offs;
        } else if symbol <= 270 {
            let k = (symbol - 263) as usize;
            let mut o = u32::from(SHORTBASES[k]) + 1;
            let sb = u32::from(SHORTBITS[k]);
            if sb > 0 {
                o += self.take(sb)?;
            }
            offs = o;
            len = 2;
            for i in (1..=3).rev() {
                self.d.oldoffset[i] = self.d.oldoffset[i - 1];
            }
            self.d.oldoffset[0] = offs;
        } else {
            let k = (symbol - 271) as usize;
            if k >= LENGTHBASES.len() {
                return Err(Error::Corrupt("bad RAR file data"));
            }
            let mut l = u32::from(LENGTHBASES[k]) + 3;
            let lb = u32::from(LENGTHBITS[k]);
            if lb > 0 {
                l += self.take(lb)?;
            }
            let offssymbol = Self::read_code(&mut self.d.offsetcode, &mut self.br)? as usize;
            if offssymbol >= OFFSETBASES.len() {
                return Err(Error::Corrupt("bad RAR file data"));
            }
            let mut o = OFFSETBASES[offssymbol] + 1;
            let ob = u32::from(OFFSETBITS[offssymbol]);
            if ob > 0 {
                if offssymbol > 9 {
                    if ob > 4 {
                        o += self.take(ob - 4)? << 4;
                    }
                    if self.d.numlowoffsetrepeats > 0 {
                        self.d.numlowoffsetrepeats -= 1;
                        o += self.d.lastlowoffset;
                    } else {
                        let low = Self::read_code(&mut self.d.lowoffsetcode, &mut self.br)?;
                        if low == 16 {
                            self.d.numlowoffsetrepeats = 15;
                            o += self.d.lastlowoffset;
                        } else {
                            o += low;
                            self.d.lastlowoffset = low;
                        }
                    }
                } else {
                    o += self.take(ob)?;
                }
            }
            if o >= 0x40000 {
                l += 1;
            }
            if o >= 0x2000 {
                l += 1;
            }
            offs = o;
            len = l;
            for i in (1..=3).rev() {
                self.d.oldoffset[i] = self.d.oldoffset[i - 1];
            }
            self.d.oldoffset[0] = offs;
        }
        self.d.lastoffset = offs;
        self.d.lastlength = len;
        self.d.lzss.emit_match(offs, len);
        Ok(())
    }

    /// The same for a block of the PPMd model.
    fn ppmd_step(&mut self, end: &mut u64) -> Result<()> {
        let sym = self.ppmd_symbol()?;
        if sym != self.d.ppmd_escape {
            self.d.lzss.emit_literal(sym as u8);
            return Ok(());
        }
        match self.ppmd_symbol()? {
            0 => self.d.start_new_table = true,
            2 => {
                self.d.file_ended = true;
                self.d.start_new_table = true;
            }
            3 => return self.read_filter(end),
            4 => {
                let mut lzss_offset = 0u32;
                for i in (0..3).rev() {
                    lzss_offset |= self.ppmd_symbol()? << (i * 8);
                }
                let length = self.ppmd_symbol()?;
                self.d.lzss.emit_match(lzss_offset + 2, length + 32);
            }
            5 => {
                let length = self.ppmd_symbol()?;
                self.d.lzss.emit_match(1, length + 4);
            }
            _ => self.d.lzss.emit_literal(sym as u8),
        }
        Ok(())
    }

    /// A byte of a filter's description, which is written like the data around it.
    fn filter_byte(&mut self) -> Result<u32> {
        if self.d.is_ppmd_block {
            self.ppmd_symbol()
        } else {
            self.take(8)
        }
    }

    fn read_filter(&mut self, end: &mut u64) -> Result<()> {
        let flags = self.filter_byte()? as u8;
        let mut length = u32::from(flags & 0x07) + 1;
        if length == 7 {
            length = self.filter_byte()? + 7;
        } else if length == 8 {
            length = self.filter_byte()? << 8;
            length |= self.filter_byte()?;
        }
        let mut code = vec![0u8; length as usize];
        for b in &mut code {
            *b = self.filter_byte()? as u8;
        }
        let position = self.d.lzss.position;
        self.d
            .filters
            .parse_filter(&code, flags, position, self.d.dictionary_size)?;
        *end = (*end).min(self.d.filters.filterstart);
        Ok(())
    }

    fn run_filters(&mut self) -> Result<()> {
        let Some((id, blocklength)) = self.d.filters.front() else {
            return Err(Error::Corrupt("bad RAR file data"));
        };
        let start = self.d.filters.filterstart;
        let end = start
            .checked_add(u64::from(blocklength))
            .ok_or(Error::Corrupt("bad RAR file data"))?;
        self.d.filters.filterstart = u64::MAX;
        let mut tend = end;
        self.expand(&mut tend)?;
        // Check if the filter stack was modified in expand().
        if self.d.filters.front().map(|f| f.0) != Some(id) {
            return Err(Error::Corrupt("bad RAR file data"));
        }
        if tend != end {
            return Err(Error::Corrupt(
                "bad RAR file data: filter block was not fully decompressed",
            ));
        }
        let in_file = self.d.offset - self.d.file_start;
        self.d.filters.run(&self.d.lzss, start, end, in_file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fls_and_window_sizes() {
        assert_eq!(rar_fls(0), 0);
        assert_eq!(rar_fls(1), 1);
        assert_eq!(rar_fls(20), 16);
        assert_eq!(rar_fls(0x8000_0001), 0x8000_0000);
    }

    #[test]
    fn overlapping_and_wrapping_matches() {
        let mut l = Lzss {
            window: vec![0; 16],
            mask: 15,
            position: 0,
        };
        for b in b"abc" {
            l.emit_literal(*b);
        }
        // A run longer than its distance repeats the pattern.
        l.emit_match(3, 9);
        assert_eq!(&l.window[..12], b"abcabcabcabc");
        // Wrap around the end of the ring.
        l.emit_match(12, 8);
        assert_eq!(l.position, 20);
        let mut out = [0u8; 8];
        l.copy_out(&mut out, 12, 8).unwrap();
        assert_eq!(&out, b"abcabcab");
        assert!(l.copy_out(&mut [0u8; 32], 0, 17).is_err());
    }
}
