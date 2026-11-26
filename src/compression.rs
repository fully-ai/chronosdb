//! Gorilla-inspired Delta-of-Delta timestamp and XOR floating-point compression.

/// A single time-series sample with millisecond timestamp and IEEE-754 float64 value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DataPoint {
    pub timestamp_ms: i64,
    pub value: f64,
}

impl DataPoint {
    pub fn new(timestamp_ms: i64, value: f64) -> Self {
        Self {
            timestamp_ms,
            value,
        }
    }
}

/// Compressed block of time-series samples using Delta-of-Delta timestamps and XOR float encoding.
#[derive(Debug, Clone, PartialEq)]
pub struct CompressedChunk {
    pub count: usize,
    pub min_ts: i64,
    pub max_ts: i64,
    pub raw_bytes: usize,
    pub compressed_bytes: Vec<u8>,
}

impl CompressedChunk {
    /// Compress a slice of time-ordered (or arbitrary) `DataPoint`s into a `CompressedChunk`.
    pub fn compress(points: &[DataPoint]) -> Self {
        let count = points.len();
        let raw_bytes = count * 16;
        if count == 0 {
            return Self {
                count: 0,
                min_ts: 0,
                max_ts: 0,
                raw_bytes: 0,
                compressed_bytes: Vec::new(),
            };
        }

        let mut min_ts = points[0].timestamp_ms;
        let mut max_ts = points[0].timestamp_ms;
        let mut writer = BitWriter::with_capacity(count * 4 + 24);

        // Header: 32-bit sample count
        writer.write_bits(count as u64, 32);

        // First sample stored uncompressed (64-bit timestamp + 64-bit float bits)
        let first = points[0];
        writer.write_bits(first.timestamp_ms as u64, 64);
        writer.write_bits(first.value.to_bits(), 64);

        let mut prev_ts = first.timestamp_ms;
        let mut prev_delta: i64 = 0;
        let mut prev_val_bits = first.value.to_bits();

        for pt in &points[1..] {
            if pt.timestamp_ms < min_ts {
                min_ts = pt.timestamp_ms;
            }
            if pt.timestamp_ms > max_ts {
                max_ts = pt.timestamp_ms;
            }

            // 1. Delta-of-Delta timestamp encoding
            let delta = pt.timestamp_ms.wrapping_sub(prev_ts);
            let dod = delta.wrapping_sub(prev_delta);
            prev_ts = pt.timestamp_ms;
            prev_delta = delta;

            if dod == 0 {
                // '0' -> delta-of-delta is 0 (1 bit total)
                writer.write_bit(false);
            } else if (-63..=64).contains(&dod) {
                // '10' + 7-bit biased integer (9 bits total)
                writer.write_bits(0b10, 2);
                writer.write_bits((dod + 63) as u64, 7);
            } else if (-255..=256).contains(&dod) {
                // '110' + 9-bit biased integer (12 bits total)
                writer.write_bits(0b110, 3);
                writer.write_bits((dod + 255) as u64, 9);
            } else if (-2047..=2048).contains(&dod) {
                // '1110' + 12-bit biased integer (16 bits total)
                writer.write_bits(0b1110, 4);
                writer.write_bits((dod + 2047) as u64, 12);
            } else {
                // '1111' + full 64-bit delta-of-delta (68 bits total)
                writer.write_bits(0b1111, 4);
                writer.write_bits(dod as u64, 64);
            }

            // 2. XOR floating-point value encoding
            let val_bits = pt.value.to_bits();
            let xor = val_bits ^ prev_val_bits;
            prev_val_bits = val_bits;

            if xor == 0 {
                // Identical float value: 1 bit '0'
                writer.write_bit(false);
            } else {
                writer.write_bit(true);
                let leading = (xor.leading_zeros() as u64).min(31);
                let trailing = xor.trailing_zeros() as u64;
                let meaningful_len = 64 - leading - trailing;
                let meaningful_bits = xor >> trailing;

                writer.write_bits(leading, 5);
                writer.write_bits(meaningful_len - 1, 6);
                writer.write_bits(meaningful_bits, meaningful_len as u32);
            }
        }

        Self {
            count,
            min_ts,
            max_ts,
            raw_bytes,
            compressed_bytes: writer.finish(),
        }
    }

    /// Decompress the chunk back into exact `DataPoint`s.
    pub fn decompress(&self) -> Result<Vec<DataPoint>, String> {
        if self.count == 0 || self.compressed_bytes.is_empty() {
            return Ok(Vec::new());
        }

        let mut reader = BitReader::new(&self.compressed_bytes);
        let count = reader.read_bits(32)? as usize;
        if count != self.count {
            return Err(format!(
                "chunk header count mismatch: expected {}, got {}",
                self.count, count
            ));
        }

        let mut out = Vec::with_capacity(count);
        let first_ts = reader.read_bits(64)? as i64;
        let first_val_bits = reader.read_bits(64)?;
        out.push(DataPoint {
            timestamp_ms: first_ts,
            value: f64::from_bits(first_val_bits),
        });

        let mut prev_ts = first_ts;
        let mut prev_delta: i64 = 0;
        let mut prev_val_bits = first_val_bits;

        for _ in 1..count {
            // Decode Delta-of-Delta timestamp
            let dod: i64 = if !reader.read_bit()? {
                0
            } else if !reader.read_bit()? {
                (reader.read_bits(7)? as i64) - 63
            } else if !reader.read_bit()? {
                (reader.read_bits(9)? as i64) - 255
            } else if !reader.read_bit()? {
                (reader.read_bits(12)? as i64) - 2047
            } else {
                reader.read_bits(64)? as i64
            };

            let delta = prev_delta.wrapping_add(dod);
            let ts = prev_ts.wrapping_add(delta);
            prev_delta = delta;
            prev_ts = ts;

            // Decode XOR float64 value
            let val_bits = if !reader.read_bit()? {
                prev_val_bits
            } else {
                let leading = reader.read_bits(5)?;
                let meaningful_len = reader.read_bits(6)? + 1;
                if leading + meaningful_len > 64 {
                    return Err("corrupt XOR float frame: bit length exceeds 64".to_string());
                }
                let trailing = 64 - leading - meaningful_len;
                let meaningful = reader.read_bits(meaningful_len as u32)?;
                let xor = if trailing == 64 {
                    0
                } else {
                    meaningful << trailing
                };
                prev_val_bits ^ xor
            };
            prev_val_bits = val_bits;

            out.push(DataPoint {
                timestamp_ms: ts,
                value: f64::from_bits(val_bits),
            });
        }

        Ok(out)
    }

    /// Ratio of uncompressed bytes to compressed bytes (e.g. `5.4` means 5.4x smaller).
    pub fn compression_ratio(&self) -> f64 {
        if self.compressed_bytes.is_empty() {
            return 1.0;
        }
        (self.raw_bytes as f64) / (self.compressed_bytes.len() as f64)
    }

    /// Percentage of storage space saved by Gorilla compression (0.0 to 100.0).
    pub fn space_savings_pct(&self) -> f64 {
        if self.raw_bytes == 0 || self.compressed_bytes.len() >= self.raw_bytes {
            return 0.0;
        }
        (1.0 - (self.compressed_bytes.len() as f64 / self.raw_bytes as f64)) * 100.0
    }

    /// Bits used per sample on average.
    pub fn bits_per_point(&self) -> f64 {
        if self.count == 0 {
            return 0.0;
        }
        (self.compressed_bytes.len() * 8) as f64 / (self.count as f64)
    }
}

struct BitWriter {
    buf: Vec<u8>,
    current_byte: u8,
    bit_pos: u8, // 0..8, MSB first
}

impl BitWriter {
    fn with_capacity(cap: usize) -> Self {
        Self {
            buf: Vec::with_capacity(cap),
            current_byte: 0,
            bit_pos: 0,
        }
    }

    #[inline]
    fn write_bit(&mut self, bit: bool) {
        if bit {
            self.current_byte |= 1 << (7 - self.bit_pos);
        }
        self.bit_pos += 1;
        if self.bit_pos == 8 {
            self.buf.push(self.current_byte);
            self.current_byte = 0;
            self.bit_pos = 0;
        }
    }

    #[inline]
    fn write_bits(&mut self, value: u64, num_bits: u32) {
        for i in (0..num_bits).rev() {
            let bit = ((value >> i) & 1) == 1;
            self.write_bit(bit);
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.bit_pos > 0 {
            self.buf.push(self.current_byte);
        }
        self.buf
    }
}

struct BitReader<'a> {
    buf: &'a [u8],
    byte_idx: usize,
    bit_pos: u8,
}

impl<'a> BitReader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self {
            buf,
            byte_idx: 0,
            bit_pos: 0,
        }
    }

    #[inline]
    fn read_bit(&mut self) -> Result<bool, String> {
        if self.byte_idx >= self.buf.len() {
            return Err("unexpected EOF while reading compressed bitstream".to_string());
        }
        let bit = ((self.buf[self.byte_idx] >> (7 - self.bit_pos)) & 1) == 1;
        self.bit_pos += 1;
        if self.bit_pos == 8 {
            self.bit_pos = 0;
            self.byte_idx += 1;
        }
        Ok(bit)
    }

    #[inline]
    fn read_bits(&mut self, num_bits: u32) -> Result<u64, String> {
        let mut acc = 0u64;
        for _ in 0..num_bits {
            acc = (acc << 1) | u64::from(self.read_bit()?);
        }
        Ok(acc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_gorilla_compression_constant_and_regular_series() {
        let base_ts = 1_700_000_000_000_i64;
        let points: Vec<DataPoint> = (0..200)
            .map(|i| DataPoint::new(base_ts + i * 10_000, 42.5))
            .collect();

        let chunk = CompressedChunk::compress(&points);
        assert_eq!(chunk.count, 200);
        assert_eq!(chunk.raw_bytes, 3200);
        // Constant value + constant step takes only 2 bits per sample after the first sample!
        assert!(
            chunk.compression_ratio() > 30.0,
            "Expected high compression ratio, got {}",
            chunk.compression_ratio()
        );

        let decoded = chunk.decompress().expect("decompress should succeed");
        assert_eq!(decoded, points);
    }

    #[test]
    fn test_gorilla_compression_varied_timestamps_and_floats() {
        let points = vec![
            DataPoint::new(1_700_000_000_000, 0.0),
            DataPoint::new(1_700_000_010_000, -123.456789),
            DataPoint::new(1_700_000_020_050, 99999.9991),
            DataPoint::new(1_700_000_030_300, std::f64::consts::PI),
            DataPoint::new(1_700_000_042_000, std::f64::consts::E),
            DataPoint::new(1_700_009_000_000, -0.0000001234),
            DataPoint::new(1_700_009_000_000, 1.0e18),
        ];

        let chunk = CompressedChunk::compress(&points);
        let decoded = chunk.decompress().expect("lossless decode");
        assert_eq!(decoded.len(), points.len());
        for (a, b) in decoded.iter().zip(points.iter()) {
            assert_eq!(a.timestamp_ms, b.timestamp_ms);
            assert_eq!(a.value.to_bits(), b.value.to_bits());
        }
    }

    #[test]
    fn test_empty_chunk_roundtrip() {
        let chunk = CompressedChunk::compress(&[]);
        assert_eq!(chunk.count, 0);
        assert_eq!(chunk.decompress().unwrap(), Vec::<DataPoint>::new());
    }
}
