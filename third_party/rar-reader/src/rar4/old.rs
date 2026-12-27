// Ported from rardecode's decode20.go, decode20_audio.go and decode20_lz.go.
//
// Copyright (c) 2015, Nicholas Waples. All rights reserved. 2-clause BSD license, see LICENSE.

//! The decoder of RAR 2.0 to 2.6: LZSS with Huffman tables, and blocks of samples of up to four channels.

use std::io::Read;

use super::huffman::HuffmanCode;
use super::{
    Lzss, LENGTHBASES, LENGTHBITS, LONGEST_MATCH, OFFSETBASES, OFFSETBITS, SHORTBASES, SHORTBITS,
};
use crate::archive::Sink;
use crate::bits::BitReader;
use crate::{Error, Limits, Result};

const MAIN_SIZE: usize = 298;
const OFFSET_SIZE: usize = 48;
const LENGTH_SIZE: usize = 28;
const AUDIO_SIZE: usize = 257;
const CHANNELS: usize = 4;
const LONGEST_CODE: u8 = 15;

/// What foretells the next sample of one channel.
#[derive(Clone, Copy, Default)]
struct Channel {
    weights: [i32; 5],
    deltas: [i32; 4],
    last_delta: i32,
    errors: [u32; 11],
    count: u32,
    last_byte: i32,
}

impl Channel {
    fn next(&mut self, coded: i32, other_delta: &mut i32) -> u8 {
        self.count = self.count.wrapping_add(1);
        self.deltas[3] = self.deltas[2];
        self.deltas[2] = self.deltas[1];
        self.deltas[1] = self.last_delta - self.deltas[0];
        self.deltas[0] = self.last_delta;
        let inputs = [
            self.deltas[0],
            self.deltas[1],
            self.deltas[2],
            self.deltas[3],
            *other_delta,
        ];
        let sum: i32 = self.weights.iter().zip(inputs).map(|(w, d)| w * d).sum();
        let foretold = ((8 * self.last_byte + sum) >> 3) & 0xff;
        let byte = foretold - coded;

        let error = i32::from(coded as i8) << 3;
        self.errors[0] += error.unsigned_abs();
        for (i, input) in inputs.into_iter().enumerate() {
            self.errors[2 * i + 1] += (error - input).unsigned_abs();
            self.errors[2 * i + 2] += (error + input).unsigned_abs();
        }
        self.last_delta = i32::from((byte - self.last_byte) as i8);
        *other_delta = self.last_delta;
        self.last_byte = byte;

        if self.count.is_multiple_of(32) {
            // The first of the smallest.
            let mut best = 0;
            for i in 1..self.errors.len() {
                if self.errors[i] < self.errors[best] {
                    best = i;
                }
            }
            self.errors = [0; 11];
            if best > 0 {
                let weight = &mut self.weights[(best - 1) / 2];
                if best % 2 == 1 {
                    *weight -= i32::from(*weight >= -16);
                } else {
                    *weight += i32::from(*weight < 16);
                }
            }
        }
        byte as u8
    }
}

/// The codes of one block.
enum Codes {
    Text {
        main: HuffmanCode,
        offset: HuffmanCode,
        length: HuffmanCode,
    },
    Audio(Vec<HuffmanCode>),
}

/// Its window, codes and histories last across the files of a solid stream.
pub(crate) struct Decoder {
    lzss: Lzss,
    codes: Option<Codes>,
    lengths: [u8; AUDIO_SIZE * CHANNELS],
    offsets: [u32; 4],
    length: u32,
    channels: [Channel; CHANNELS],
    channel: usize,
    delta: i32,
}

impl Decoder {
    pub(crate) fn new(window: u32, limits: &Limits) -> Result<Self> {
        Ok(Self {
            lzss: Lzss::new(window, limits)?,
            codes: None,
            lengths: [0; AUDIO_SIZE * CHANNELS],
            offsets: [0; 4],
            length: 0,
            channels: Default::default(),
            channel: 0,
            delta: 0,
        })
    }

    /// Decodes the next file of the stream. There is no mark at its end, only its size.
    pub(crate) fn decode_file(
        &mut self,
        input: &mut dyn Read,
        unp_size: u64,
        more: bool,
        sink: &mut Sink<'_>,
    ) -> Result<()> {
        let mut br = BitReader::new(input);
        let result = self.run(&mut br, unp_size, sink);
        if result.is_ok() && more {
            self.end_block(&mut br);
        }
        match br.error.take() {
            Some(e) => result.and(Err(Error::from(e))),
            None => result,
        }
    }

    fn run(&mut self, br: &mut BitReader<'_>, unp_size: u64, sink: &mut Sink<'_>) -> Result<()> {
        let start = self.lzss.position;
        let end = start
            .checked_add(unp_size)
            .ok_or(Error::Corrupt("invalid sizes specified"))?;
        let most = u64::from(
            (self.lzss.size() as u32)
                .saturating_sub(LONGEST_MATCH)
                .max(1),
        );
        let mut written = start;
        while written < end {
            let until = end.min(written + most);
            while self.lzss.position < until {
                self.step(br)?;
            }
            let n = self.lzss.position.min(end) - written;
            self.lzss.put(written, n, sink)?;
            written += n;
        }
        Ok(())
    }

    fn step(&mut self, br: &mut BitReader<'_>) -> Result<()> {
        if self.codes.is_none() {
            self.read_codes(br)?;
        }
        let symbol = match &mut self.codes {
            None => return Err(Error::Corrupt("no codes")),
            Some(Codes::Audio(codes)) => {
                let code = &mut codes[self.channel];
                let symbol = code.read_symbol(br)?.ok_or(Error::Truncated)?;
                if symbol == 256 {
                    self.codes = None;
                    return Ok(());
                }
                let count = codes.len();
                let byte = self.channels[self.channel].next(symbol as i32, &mut self.delta);
                self.lzss.emit_literal(byte);
                self.channel = (self.channel + 1) % count;
                return Ok(());
            }
            Some(Codes::Text { main, .. }) => main.read_symbol(br)?.ok_or(Error::Truncated)?,
        };
        let offset = match symbol {
            0..=255 => {
                self.lzss.emit_literal(symbol as u8);
                return Ok(());
            }
            256 => self.offsets[0],
            257..=260 => {
                let offset = self.offsets[(symbol - 257) as usize];
                let Some(Codes::Text { length, .. }) = &mut self.codes else {
                    return Err(Error::Corrupt("no codes"));
                };
                let k = length.read_symbol(br)?.ok_or(Error::Truncated)? as usize;
                self.length = with_extra(br, u32::from(LENGTHBASES[k]) + 2, LENGTHBITS[k])?
                    + u32::from(offset >= 0x101)
                    + u32::from(offset >= 0x2000)
                    + u32::from(offset >= 0x40000);
                offset
            }
            261..=268 => {
                let k = (symbol - 261) as usize;
                self.length = 2;
                with_extra(br, u32::from(SHORTBASES[k]) + 1, SHORTBITS[k])?
            }
            269 => {
                self.codes = None;
                return Ok(());
            }
            _ => {
                let k = (symbol - 270) as usize;
                let length = with_extra(br, u32::from(LENGTHBASES[k]) + 3, LENGTHBITS[k])?;
                let Some(Codes::Text { offset, .. }) = &mut self.codes else {
                    return Err(Error::Corrupt("no codes"));
                };
                let k = offset.read_symbol(br)?.ok_or(Error::Truncated)? as usize;
                let offset = with_extra(br, OFFSETBASES[k] + 1, OFFSETBITS[k])?;
                self.length = length + u32::from(offset >= 0x2000) + u32::from(offset >= 0x40000);
                offset
            }
        };
        self.offsets.copy_within(..3, 1);
        self.offsets[0] = offset;
        self.lzss.emit_match(offset, self.length);
        Ok(())
    }

    fn read_codes(&mut self, br: &mut BitReader<'_>) -> Result<()> {
        let is_audio = take(br, 1)? != 0;
        if take(br, 1)? == 0 {
            self.lengths.fill(0);
        }
        self.codes = Some(if is_audio {
            let count = take(br, 2)? as usize + 1;
            if self.channel >= count {
                self.channel = 0;
            }
            let lengths = &mut self.lengths[..count * AUDIO_SIZE];
            read_lengths(br, lengths)?;
            let codes = lengths
                .as_chunks::<AUDIO_SIZE>()
                .0
                .iter()
                .map(|lengths| HuffmanCode::create(lengths, LONGEST_CODE));
            Codes::Audio(codes.collect::<Result<_>>()?)
        } else {
            let lengths = &mut self.lengths[..MAIN_SIZE + OFFSET_SIZE + LENGTH_SIZE];
            read_lengths(br, lengths)?;
            let (main, rest) = lengths.split_at(MAIN_SIZE);
            let (offset, length) = rest.split_at(OFFSET_SIZE);
            Codes::Text {
                main: HuffmanCode::create(main, LONGEST_CODE)?,
                offset: HuffmanCode::create(offset, LONGEST_CODE)?,
                length: HuffmanCode::create(length, LONGEST_CODE)?,
            }
        });
        Ok(())
    }

    /// The codes for the next file of a solid stream may lie behind the end of this one.
    fn end_block(&mut self, br: &mut BitReader<'_>) {
        let (code, mark) = match &mut self.codes {
            None => return,
            Some(Codes::Text { main, .. }) => (main, 269),
            Some(Codes::Audio(codes)) => (&mut codes[self.channel], 256),
        };
        if !matches!(code.read_symbol(br), Ok(Some(symbol)) if symbol == mark) {
            return;
        }
        let before = (self.codes.take(), self.lengths, self.channel);
        if self.read_codes(br).is_err() {
            // These were the bits that fill the last byte.
            (self.codes, self.lengths, self.channel) = before;
        }
    }
}

fn take(br: &mut BitReader<'_>, bits: u32) -> Result<u32> {
    br.take(bits).ok_or(Error::Truncated)
}

fn with_extra(br: &mut BitReader<'_>, base: u32, bits: u8) -> Result<u32> {
    Ok(base + take(br, bits.into())?)
}

/// Adds the lengths to those that were there.
fn read_lengths(br: &mut BitReader<'_>, lengths: &mut [u8]) -> Result<()> {
    let mut first = [0u8; 19];
    for length in &mut first {
        *length = take(br, 4)? as u8;
    }
    let mut code = HuffmanCode::create(&first, LONGEST_CODE)?;
    let mut i = 0;
    while i < lengths.len() {
        let symbol = code.read_symbol(br)?.ok_or(Error::Truncated)?;
        let (value, count) = match symbol {
            0..=15 => {
                lengths[i] = (lengths[i] + symbol as u8) & 15;
                i += 1;
                continue;
            }
            16 if i == 0 => return Err(Error::Corrupt("a table that repeats nothing")),
            16 => (lengths[i - 1], take(br, 2)? + 3),
            17 => (0, take(br, 3)? + 3),
            _ => (0, take(br, 7)? + 11),
        };
        let end = (i + count as usize).min(lengths.len());
        lengths[i..end].fill(value);
        i = end;
    }
    Ok(())
}
