//! Just enough of the DER encoding to read signatures and certificates.

/// One element after the other, in the order of the data.
#[derive(Clone, Copy)]
pub(crate) struct Der<'a>(pub &'a [u8]);

#[derive(Clone, Copy)]
pub(crate) struct Element<'a> {
    pub tag: u8,
    /// With its tag and length.
    pub whole: &'a [u8],
    pub body: &'a [u8],
}

pub(crate) const INTEGER: u8 = 0x02;
pub(crate) const BITS: u8 = 0x03;
pub(crate) const BYTES: u8 = 0x04;
pub(crate) const NAME: u8 = 0x06;
pub(crate) const SEQUENCE: u8 = 0x30;
pub(crate) const SET: u8 = 0x31;

impl<'a> Iterator for Der<'a> {
    type Item = Element<'a>;

    /// None at the end, and where the data is no DER.
    fn next(&mut self) -> Option<Element<'a>> {
        let data = self.0;
        let (tag, first) = (*data.first()?, usize::from(*data.get(1)?));
        let (start, len) = if first < 0x80 {
            (2, first)
        } else {
            let digits = data.get(2..2 + (first & 0x7f)).filter(|d| (1..=4).contains(&d.len()))?;
            let len = digits.iter().fold(0, |len, digit| len << 8 | usize::from(*digit));
            (2 + digits.len(), len)
        };
        let end = start.checked_add(len)?;
        let element = Element {
            tag,
            whole: data.get(..end)?,
            body: &data[start..end],
        };
        self.0 = &data[end..];
        Some(element)
    }
}

impl<'a> Der<'a> {
    /// The next element, when it is of this kind.
    pub fn need(&mut self, tag: u8) -> Option<Element<'a>> {
        self.next().filter(|element| element.tag == tag)
    }
    /// The next element, when it is of this kind; otherwise it stays.
    pub fn need_if(&mut self, tag: u8) -> Option<Element<'a>> {
        let mut rest = *self;
        let found = rest.need(tag)?;
        *self = rest;
        Some(found)
    }
}

impl<'a> Element<'a> {
    pub fn inside(&self) -> Der<'a> {
        Der(self.body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn short_and_long_lengths() {
        let mut data = vec![SEQUENCE, 0x82, 0x01, 0x00];
        data.extend([7; 256]);
        data.extend([INTEGER, 1, 5, SET, 0]);
        let found: Vec<(u8, usize)> = Der(&data).map(|e| (e.tag, e.body.len())).collect();
        assert_eq!(found, [(SEQUENCE, 256), (INTEGER, 1), (SET, 0)]);
        assert!(Der(&data[..200]).next().is_none());
        assert!(Der(&[SEQUENCE, 0x80, 0, 0]).next().is_none());
    }

    proptest! {
        #[test]
        fn any_bytes(data in proptest::collection::vec(any::<u8>(), 0..64)) {
            Der(&data).for_each(|element| element.inside().for_each(drop));
        }
    }
}
