//! Reading numbers from a file that may be cut short or lie about its sizes.

use crate::MeshError;

/// Bytes still to be read. Every read is checked, and a count is believed only as far
/// as the bytes left could hold that many.
#[derive(Clone)]
pub(crate) struct Reader<'b> {
    rest: &'b [u8],
}

impl<'b> Reader<'b> {
    pub fn new(bytes: &'b [u8]) -> Self {
        Reader { rest: bytes }
    }

    pub fn left(&self) -> usize {
        self.rest.len()
    }

    pub fn take(&mut self, count: usize) -> Result<&'b [u8], MeshError> {
        let (taken, rest) = self.rest.split_at_checked(count).ok_or(MeshError::Short)?;
        self.rest = rest;
        Ok(taken)
    }

    /// `count` things of `size` bytes each.
    pub fn items(
        &mut self,
        count: usize,
        size: usize,
    ) -> Result<std::slice::ChunksExact<'b, u8>, MeshError> {
        let bytes = count.checked_mul(size).ok_or(MeshError::Short)?;
        Ok(self.take(bytes)?.chunks_exact(size))
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], MeshError> {
        self.take(N)?.try_into().map_err(|_| MeshError::Short)
    }

    pub fn u8(&mut self) -> Result<u8, MeshError> {
        Ok(self.array::<1>()?[0])
    }

    pub fn u16(&mut self) -> Result<u16, MeshError> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    pub fn u32(&mut self) -> Result<u32, MeshError> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    pub fn i32(&mut self) -> Result<i32, MeshError> {
        Ok(i32::from_le_bytes(self.array()?))
    }

    pub fn f32(&mut self) -> Result<f32, MeshError> {
        Ok(f32::from_le_bytes(self.array()?))
    }

    /// A count of 32 bits.
    pub fn count(&mut self) -> Result<usize, MeshError> {
        Ok(self.u32()? as usize)
    }

    /// A number in groups of seven bits, the lowest first, as Draco writes one.
    pub fn varint(&mut self) -> Result<u64, MeshError> {
        let mut value = 0;
        for shift in (0..64).step_by(7) {
            let byte = self.u8()?;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(MeshError::Damaged("a number runs on too long"))
    }
}

/// The float at `at` in a record whose length is known to hold it.
pub(crate) fn float(record: &[u8], at: usize) -> f32 {
    f32::from_bits(whole(record, at))
}

/// The whole number at `at` in a record whose length is known to hold it.
pub(crate) fn whole(record: &[u8], at: usize) -> u32 {
    record
        .get(at..at + 4)
        .and_then(|bytes| bytes.try_into().ok())
        .map_or(0, u32::from_le_bytes)
}
