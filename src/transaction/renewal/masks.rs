//! Sum an amount and two independent masks. Only the amount wraps at
//! 2^64. Both group equations must match the reconstructed integer.
use super::*;
use sha3::digest::XofReader;

#[derive(Clone, zeroize::ZeroizeOnDrop)]
pub(super) struct Share {
    pub value: u64,
    pub ordinary: Scalar,
    pub audit: Fr,
}

impl Encode for Share {
    fn encode(&self, out: &mut Vec<u8>) {
        self.value.encode(out);
        self.ordinary.encode(out);
        self.audit.encode(out);
    }
}

impl Decode for Share {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            value: u64::decode(r)?,
            ordinary: Scalar::decode(r)?,
            audit: Fr::decode(r)?,
        })
    }
}

impl Share {
    pub fn zero() -> Self {
        Self {
            value: 0,
            ordinary: Scalar::ZERO,
            audit: Fr::zero(),
        }
    }

    pub fn commitment(&self) -> Hash {
        hash(b"renewal/share/v7", &[&self.bytes()])
    }

    pub fn add(&mut self, other: &Self) {
        self.value = self.value.wrapping_add(other.value);
        self.ordinary += other.ordinary;
        self.audit += other.audit;
    }

    // One ECDH pad for each unordered pair of destination keys. The
    // endpoints apply opposite signs, independently in all three groups.
    pub fn masked(
        directory: &Directory,
        slot: usize,
        secret: Scalar,
        value: u64,
        mask: Scalar,
    ) -> Result<Self> {
        require(
            directory.keys.get(slot) == Some(&(crate::crypto::curve::G * secret)),
            "wrong renewal key",
        )?;
        let mut share = Self {
            value,
            ordinary: mask,
            audit: compact::audit_mask(mask),
        };
        for (i, key) in directory.keys.iter().enumerate() {
            if i == slot {
                continue;
            }
            let point = Zeroizing::new((*key * secret).compress());
            let edge = [slot.min(i) as u8, slot.max(i) as u8];
            let pad = Self::pad(directory.id, edge, &point);
            if i > slot {
                share.add(&pad);
            } else {
                share.value = share.value.wrapping_sub(pad.value);
                share.ordinary -= pad.ordinary;
                share.audit -= pad.audit;
            }
        }
        Ok(share)
    }

    fn pad(id: Hash, edge: [u8; 2], point: &Compressed) -> Self {
        let fields: [&[u8]; 3] = [&id, &edge, point];
        let mut stream = crate::crypto::stream(b"renewal/pad/v7", &fields);
        let mut buf = Zeroizing::new([0u8; WIDTH]);
        stream.read(&mut buf[..8]);
        let value = u64::from_le_bytes(buf[..8].try_into().unwrap());
        let ordinary = loop {
            stream.read(&mut *buf);
            buf[WIDTH - 1] &= 7;
            if let Ok(v) = Scalar::from_bytes(&*buf) {
                break v;
            }
        };
        let audit = loop {
            stream.read(&mut buf[..32]);
            buf[31] &= 127;
            if let Ok(v) = <Fr as Decode>::from_bytes(&buf[..32]) {
                break v;
            }
        };
        Self {
            value,
            ordinary,
            audit,
        }
    }
}
