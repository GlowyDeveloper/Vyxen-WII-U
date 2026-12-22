use crate::error::CoreError;
use alloc::vec::Vec;

pub struct MSBBitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit_buf: u64,
    bit_count: u32,
}

impl<'a> MSBBitReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            bit_buf: 0,
            bit_count: 0,
        }
    }

    #[inline]
    pub fn refill(&mut self) {
        if let Some(chunk) = self.data.get(self.pos..self.pos + 8) {
            let word = u64::from_be_bytes(chunk.try_into().unwrap());
            self.bit_buf |= word >> self.bit_count;
            self.pos += ((63 - self.bit_count) >> 3) as usize;
            self.bit_count |= 56;
        } else {
            while self.bit_count <= 55 {
                let Some(&byte) = self.data.get(self.pos) else {
                    break;
                };
                self.pos += 1;
                self.bit_buf |= (byte as u64) << (56 - self.bit_count);
                self.bit_count += 8;
            }
        }
    }

    #[inline]
    pub fn peek_bits(&mut self, count: u8) -> u64 {
        debug_assert!(count <= 56);
        if count == 0 {
            return 0;
        }
        let count = count as u32;
        if self.bit_count < count {
            self.refill();
        }
        self.bit_buf >> (64 - count)
    }

    #[inline]
    pub fn consume_bits(&mut self, count: u8) {
        let count = (count as u32).min(self.bit_count).min(63);
        self.bit_buf <<= count;
        self.bit_count -= count;
    }

    #[inline]
    pub fn read_bits(&mut self, count: u8) -> Result<u64, CoreError> {
        debug_assert!(count <= 56);
        if count == 0 {
            return Ok(0);
        }
        let count = count as u32;

        if self.bit_count < count {
            self.refill();
            if self.bit_count < count {
                return Err(CoreError::UnexpectedEof(self.pos, self.data.len()));
            }
        }

        let result = self.bit_buf >> (64 - count);
        self.bit_buf <<= count;
        self.bit_count -= count;
        Ok(result)
    }

    #[inline]
    pub fn read_rice(&mut self, k: u32) -> Result<u32, CoreError> {
        debug_assert!(k <= 31);
        if self.bit_count < 48 {
            self.refill();
        }
        let lz = self.bit_buf.leading_zeros();
        let total = lz + 1 + k;
        if total <= self.bit_count {
            let low = ((self.bit_buf << (lz + 1)) >> 1) >> (63 - k);
            self.bit_buf <<= total;
            self.bit_count -= total;
            return Ok((((lz as u64) << k) | low) as u32);
        }
        let q = self.read_unary()?;
        let low = self.read_bits(k as u8)?;
        Ok((((q as u64) << k) | low) as u32)
    }

    pub fn read_unary(&mut self) -> Result<u32, CoreError> {
        let mut zeros = 0u32;
        loop {
            if self.bit_count == 0 {
                self.refill();
                if self.bit_count == 0 {
                    return Err(CoreError::UnexpectedEof(self.pos, self.data.len()));
                }
            }

            let lz = self.bit_buf.leading_zeros().min(self.bit_count);

            if lz < self.bit_count {
                zeros += lz;
                let consumed = lz + 1;
                self.bit_buf <<= consumed;
                self.bit_count -= consumed;
                return Ok(zeros);
            } else {
                zeros += self.bit_count;
                self.bit_buf = 0;
                self.bit_count = 0;
            }
        }
    }

    pub fn bits_read(&self) -> usize {
        self.pos * 8 - self.bit_count as usize
    }

    pub fn bytes_consumed(&self) -> usize {
        self.bits_read().div_ceil(8)
    }

    pub fn data_read(&self) -> &[u8] {
        &self.data[0..self.bytes_consumed()]
    }

    pub fn drain_read(&mut self) -> &'a [u8] {
        let bytes_consumed = self.bits_read() / 8;
        let result = &self.data[..bytes_consumed];
        self.data = &self.data[bytes_consumed..];
        self.pos -= bytes_consumed;
        result
    }

    pub fn skip_bits(&mut self, mut count: usize) -> Result<(), CoreError> {
        while count > 0 {
            let step = count.min(56) as u8;
            self.read_bits(step)?;
            count -= step as usize;
        }
        Ok(())
    }
}

pub struct LSBBitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit_buf: u64,
    bit_count: u32,
}

impl<'a> LSBBitReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            bit_buf: 0,
            bit_count: 0,
        }
    }

    #[inline]
    pub fn refill(&mut self) {
        if let Some(chunk) = self.data.get(self.pos..self.pos + 8) {
            let word = u64::from_le_bytes(chunk.try_into().unwrap());
            self.bit_buf |= word << self.bit_count;
            self.pos += ((63 - self.bit_count) >> 3) as usize;
            self.bit_count |= 56;
        } else {
            while self.bit_count <= 55 {
                let Some(&byte) = self.data.get(self.pos) else {
                    break;
                };
                self.pos += 1;
                self.bit_buf |= (byte as u64) << self.bit_count;
                self.bit_count += 8;
            }
        }
    }

    #[inline]
    pub fn peek_bits(&mut self, count: u8) -> u64 {
        debug_assert!(count <= 56);
        if count == 0 {
            return 0;
        }
        let count = count as u32;
        if self.bit_count < count {
            self.refill();
        }
        self.bit_buf & ((1u64 << count) - 1)
    }

    #[inline(always)]
    pub fn peek_bits_nonzero(&mut self, count: u8) -> u64 {
        debug_assert!(count > 0 && count <= 56);
        let count = count as u32;
        if self.bit_count < count {
            self.refill();
        }
        self.bit_buf & ((1u64 << count) - 1)
    }

    #[inline]
    pub fn consume_bits(&mut self, count: u8) {
        let count = (count as u32).min(self.bit_count).min(63);
        self.bit_buf >>= count;
        self.bit_count -= count;
    }

    #[inline(always)]
    pub fn consume_bits_fast(&mut self, count: u8) {
        debug_assert!((count as u32) <= self.bit_count && count < 64);
        self.bit_buf >>= count;
        self.bit_count -= count as u32;
    }

    #[inline]
    pub fn read_bits(&mut self, count: u8) -> Result<u64, CoreError> {
        debug_assert!(count <= 56);
        if count == 0 {
            return Ok(0);
        }
        let count = count as u32;

        if self.bit_count < count {
            self.refill();
            if self.bit_count < count {
                return Err(CoreError::UnexpectedEof(self.pos, self.data.len()));
            }
        }

        let result = self.bit_buf & ((1u64 << count) - 1);
        self.bit_buf >>= count;
        self.bit_count -= count;
        Ok(result)
    }

    pub fn skip_bits(&mut self, mut count: usize) -> Result<(), CoreError> {
        while count > 0 {
            let step = count.min(56) as u8;
            self.read_bits(step)?;
            count -= step as usize;
        }
        Ok(())
    }

    pub fn align_to_byte(&mut self) {
        self.consume_bits((self.bit_count % 8) as u8);
    }

    pub fn read_bytes(&mut self, len: usize, out: &mut Vec<u8>) -> Result<(), CoreError> {
        debug_assert!(self.bit_count % 8 == 0);
        let start = self.pos - (self.bit_count / 8) as usize;
        let bytes = self
            .data
            .get(start..start + len)
            .ok_or(CoreError::UnexpectedEof(start, self.data.len()))?;
        out.extend_from_slice(bytes);
        self.pos = start + len;
        self.bit_buf = 0;
        self.bit_count = 0;
        Ok(())
    }
}
