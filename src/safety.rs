//! Evidence that can be checked against fixed protocol parameters or the
//! receiving node's own accepted history. No arbitrary public keys or rings
//! supplied by the reporter are trusted.
use crate::codec::{Decode, Encode, Reader};
use crate::crypto::{
    curve::{Compressed, Point},
    hash,
    relation::Proof,
};
use crate::ledger::Ledger;
use crate::node::Node;
use crate::output::Role;
use crate::protocol::{OutputId, Strand};
use crate::{Error, Hash, Result, require};

#[derive(Clone, Copy)]
pub struct SafetyProof(Evidence);

#[derive(Clone, Copy)]
enum Evidence {
    Generator(Proof),
    // A replay request. No amounts, balances or verdict come from a peer.
    Accounting {
        strand: Strand,
        tip: Hash,
    },
    Excluded {
        strand: Strand,
        source: OutputId,
        master: Hash,
        image: Compressed,
        link: Proof,
    },
}

impl Encode for SafetyProof {
    fn encode(&self, out: &mut Vec<u8>) {
        match self.0 {
            Evidence::Accounting { strand, tip } => {
                3u8.encode(out);
                strand.encode(out);
                tip.encode(out);
            }
            Evidence::Generator(proof) => {
                0u8.encode(out);
                proof.encode(out);
            }
            Evidence::Excluded {
                strand,
                source,
                master,
                image,
                link,
            } => {
                2u8.encode(out);
                strand.encode(out);
                source.encode(out);
                master.encode(out);
                image.encode(out);
                link.encode(out);
            }
        }
    }
}

impl Decode for SafetyProof {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        Ok(Self(match u8::decode(input)? {
            0 => Evidence::Generator(Proof::decode(input)?),
            3 => Evidence::Accounting {
                strand: Strand::decode(input)?,
                tip: input.array()?,
            },
            2 => Evidence::Excluded {
                strand: Strand::decode(input)?,
                source: OutputId::decode(input)?,
                master: input.array()?,
                image: input.array()?,
                link: Proof::decode(input)?,
            },
            _ => return Err(Error("unknown safety proof")),
        }))
    }
}

fn message(strand: Strand, source: OutputId, master: Hash) -> Hash {
    hash(
        b"safety/excluded/v4",
        &[&strand.bytes(), &source.bytes(), &master],
    )
}

impl SafetyProof {
    pub(crate) fn accounting(chain: &Ledger) -> Self {
        Self(Evidence::Accounting {
            strand: chain.strand(),
            tip: chain.tip(),
        })
    }

    pub fn verify(&self, node: &Node) -> Result<()> {
        match self.0 {
            Evidence::Accounting { strand, tip } => {
                let chain = node.ledger(strand);
                require(chain.tip() == tip, "different accounting tip")?;
                require(
                    chain.audit_supply().is_err(),
                    "accepted accounting is consistent",
                )
            }
            Evidence::Generator(proof) => proof.verify_generator(),
            Evidence::Excluded {
                strand,
                source,
                master,
                image,
                link,
            } => {
                let chain = node.ledger(strand);
                let image = Point::decompress(image)?;
                require(
                    chain.excluded_master(source, image)? == master,
                    "different spend history",
                )?;
                let output = chain.output(source).ok_or(Error("missing source output"))?;
                let key = output.record().public(Role::Ordinary)?;
                link.verify_binding(&message(strand, source, master), key, image)
            }
        }
    }

    pub(crate) fn excluded(
        chain: &Ledger,
        source: OutputId,
        secret: crate::crypto::curve::Scalar,
    ) -> Result<Self> {
        let image = crate::crypto::clsag::key_image(secret);
        let master = chain.excluded_master(source, image)?;
        let strand = chain.strand();
        let link = Proof::bind_image(
            &message(strand, source, master),
            secret,
            &mut rand_core::OsRng,
        );
        Ok(Self(Evidence::Excluded {
            strand,
            source,
            master,
            image: image.compress(),
            link,
        }))
    }
}
