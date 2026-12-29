//! Offline invoices use a fresh, receiver-generated destination. The
//! receiver computes its CLSAG image before any payment. Derive a mask and
//! a distinct one-use AEAD key from the same ephemeral exchange.
use super::*;

#[derive(Clone)]
pub(crate) struct InvoiceOutput {
    pub value: Point,
    pub destination: Point,
    ephemeral: Point,
    ciphertext: [u8; 24],
}

impl Encode for InvoiceOutput {
    fn encode(&self, out: &mut Vec<u8>) {
        self.value.encode(out);
        self.destination.encode(out);
        self.ephemeral.encode(out);
        self.ciphertext.encode(out);
    }
}

impl Decode for InvoiceOutput {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            value: Point::decode(input)?,
            destination: Point::decode(input)?,
            ephemeral: Point::decode(input)?,
            ciphertext: input.array()?,
        })
    }
}

fn keys(
    shared: Point,
    ephemeral: Point,
    destination: Point,
    strand: Strand,
    reward: bool,
) -> (XChaCha20Poly1305, Scalar) {
    let secret = Zeroizing::new(shared.compress());
    let public = ephemeral.compress();
    let recipient = destination.compress();
    let context = [strand.index() as u8, u8::from(reward)];
    let fields: &[&[u8]] = &[&secret[..], &public, &recipient, &context];
    let key = Zeroizing::new(hash(b"fail-stop/invoice-key/v1", fields));
    let mask = if reward {
        Scalar::ZERO
    } else {
        challenge(b"fail-stop/invoice-mask/v1", fields)
    };
    (XChaCha20Poly1305::new((&*key).into()), mask)
}

impl InvoiceOutput {
    pub fn create(
        address: Address,
        strand: Strand,
        amount: u64,
        reward: bool,
        rng: &mut impl CryptoRngCore,
    ) -> Result<(Self, Scalar)> {
        let secret = Zeroizing::new(random(rng));
        let ephemeral = G * *secret;
        let destination = address.spend;
        let (cipher, mask) = keys(
            address.view * *secret,
            ephemeral,
            destination,
            strand,
            reward,
        );
        let value = commitment(amount, mask);
        require(!value.is_identity(), "identity invoice commitment")?;
        let mut bytes = Zeroizing::new(Vec::with_capacity(24));
        amount.encode(&mut bytes);
        cipher
            .encrypt_in_place(&[0; 24].into(), &value.compress(), &mut *bytes)
            .map_err(|_| Error("invoice encryption failed"))?;
        let ciphertext = bytes[..]
            .try_into()
            .map_err(|_| Error("wrong invoice length"))?;
        Ok((
            Self {
                value,
                destination,
                ephemeral,
                ciphertext,
            },
            mask,
        ))
    }

    pub fn open(&self, account: &Account, strand: Strand, reward: bool) -> Result<Opening> {
        let secret = account.spend;
        require(G * secret == self.destination, "wrong invoice destination")?;
        let (cipher, mask) = keys(
            self.ephemeral * account.view,
            self.ephemeral,
            self.destination,
            strand,
            reward,
        );
        let mut bytes = Zeroizing::new(self.ciphertext.to_vec());
        cipher
            .decrypt_in_place(&[0; 24].into(), &self.value.compress(), &mut *bytes)
            .map_err(|_| Error("invoice decryption failed"))?;
        let amount = u64::from_bytes(&bytes)?;
        require(
            commitment(amount, mask) == self.value,
            "wrong invoice opening",
        )?;
        Ok(Opening {
            debit: serial::opening(account.spend, mask),
            secret,
            amount,
            mask,
        })
    }
}

// Keep the normal in-memory delivery for wallet scans and pinned compact
// records. The transaction wire needs only the authenticated amount and
// the key derivation nonce. The encrypted mask and repeated scale disappear.
impl Output {
    pub(crate) fn from_invoice(
        delivery: InvoiceOutput,
        address: Address,
        nonce: Hash,
        scale: DecimalScale,
        amount: u64,
        mask: Scalar,
    ) -> Self {
        let mut ciphertext = [0; 76];
        ciphertext[..24].copy_from_slice(&delivery.ciphertext);
        Self {
            scale,
            value: delivery.value,
            recipient: Delivery {
                key: delivery.destination,
                ephemeral: delivery.ephemeral,
                ciphertext,
            },
            lock: None,
            invoice: Some(nonce),
            debit: Some(Box::new(serial::destination(address.debit, mask))),
            first_split: false,
            binding: Some(Box::new(Binding::normalized(amount, mask))),
        }
    }

    pub(super) fn invoice_delivery(&self) -> InvoiceOutput {
        InvoiceOutput {
            value: self.value,
            destination: self.recipient.key,
            ephemeral: self.recipient.ephemeral,
            ciphertext: self.recipient.ciphertext[..24].try_into().unwrap(),
        }
    }
}
