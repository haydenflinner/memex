//! A 32-bit binary arithmetic coder without carry propagation.
//!
//! The coder keeps an interval [x1, x2] of 32-bit values. To code a bit
//! with P(1) = p/4096 it splits the interval at
//! `xmid = x1 + (x2 - x1) * p / 4096` (computed in two parts so nothing
//! overflows): a 1 keeps [x1, xmid], a 0 keeps [xmid + 1, x2]. When the
//! top bytes of x1 and x2 agree, that byte can never change again, so it
//! is written out and both ends shift left by 8 (x2 fills with 1s).
//! The interval can then never straddle a byte boundary for long, which
//! is why no carry handling is needed; the cost is a slight loss when it
//! sits just around a boundary, well under 0.01%.
//!
//! The flush writes one byte b = top(x1) + 1. The decoder pads its input
//! with zero bytes, so it reads b followed by zeros, which lies inside
//! (x1, x2] because top(x1) < top(x2) after normalising.

pub struct Encoder {
    x1: u32,
    x2: u32,
    out: Vec<u8>,
}

#[inline(always)]
fn split(x1: u32, x2: u32, p: u32) -> u32 {
    let r = x2 - x1;
    x1 + (r >> 12) * p + (((r & 0xfff) * p) >> 12)
}

impl Encoder {
    pub fn new(out: Vec<u8>) -> Self {
        Encoder { x1: 0, x2: 0xffff_ffff, out }
    }

    /// Code bit `y` with P(1) = p / 4096, 0 < p < 4096.
    #[inline]
    pub fn encode(&mut self, y: u32, p: u32) {
        let xmid = split(self.x1, self.x2, p);
        if y == 1 {
            self.x2 = xmid;
        } else {
            self.x1 = xmid + 1;
        }
        while (self.x1 ^ self.x2) & 0xff00_0000 == 0 {
            self.out.push((self.x2 >> 24) as u8);
            self.x1 <<= 8;
            self.x2 = (self.x2 << 8) | 255;
        }
    }

    pub fn finish(mut self) -> Vec<u8> {
        self.out.push(((self.x1 >> 24) + 1) as u8);
        self.out
    }
}

pub struct Decoder<'a> {
    x1: u32,
    x2: u32,
    x: u32,
    src: &'a [u8],
    at: usize,
}

impl<'a> Decoder<'a> {
    pub fn new(src: &'a [u8]) -> Self {
        let mut d = Decoder { x1: 0, x2: 0xffff_ffff, x: 0, src, at: 0 };
        for _ in 0..4 {
            d.x = (d.x << 8) | d.next() as u32;
        }
        d
    }

    #[inline]
    fn next(&mut self) -> u8 {
        let b = self.src.get(self.at).copied().unwrap_or(0);
        self.at += 1;
        b
    }

    #[inline]
    pub fn decode(&mut self, p: u32) -> u32 {
        let xmid = split(self.x1, self.x2, p);
        let y = (self.x <= xmid) as u32;
        if y == 1 {
            self.x2 = xmid;
        } else {
            self.x1 = xmid + 1;
        }
        while (self.x1 ^ self.x2) & 0xff00_0000 == 0 {
            self.x1 <<= 8;
            self.x2 = (self.x2 << 8) | 255;
            self.x = (self.x << 8) | self.next() as u32;
        }
        y
    }
}
