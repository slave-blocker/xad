//! Authenticated wallet snapshots. Never write plaintext key material.
//! Saving is create-only so interrupted writes cannot corrupt an older backup.
use super::{Wallet, swap::Session};
use crate::codec::{Decode, Encode, Reader};
use crate::crypto::curve::Scalar;
use crate::output::Account;
use crate::{Error, Result, require};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{
    XChaCha20Poly1305,
    aead::{AeadInPlace, KeyInit},
};
use rand_core::{OsRng, RngCore};
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
use zeroize::Zeroizing;

const MAGIC: &[u8; 8] = b"XADKEY01";
const MAX_VAULT: usize = 16 * 1024 * 1024;
pub(super) const MAX_SESSIONS: usize = 4096;

fn cipher(password: &[u8], salt: &[u8]) -> Result<XChaCha20Poly1305> {
    require(!password.is_empty(), "empty wallet password")?;
    let params =
        Params::new(64 * 1024, 3, 1, Some(32)).map_err(|_| Error("invalid KDF settings"))?;
    let kdf = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = Zeroizing::new([0; 32]);
    kdf.hash_password_into(password, salt, &mut *key)
        .map_err(|_| Error("key derivation failed"))?;
    Ok(XChaCha20Poly1305::new((&*key).into()))
}

impl Wallet {
    pub fn encrypt(&self, password: &[u8]) -> Result<Vec<u8>> {
        require(self.sessions.len() <= MAX_SESSIONS, "too many saved swaps")?;
        let mut salt = [0; 16];
        let mut nonce = [0; 24];
        OsRng
            .try_fill_bytes(&mut salt)
            .map_err(|_| Error("entropy unavailable"))?;
        OsRng
            .try_fill_bytes(&mut nonce)
            .map_err(|_| Error("entropy unavailable"))?;
        let cipher = cipher(password, &salt)?;
        let capacity = 256
            + self
                .sessions
                .values()
                .map(Session::storage_bound)
                .sum::<usize>();
        require(capacity <= MAX_VAULT, "wallet file too large")?;
        let mut payload = Zeroizing::new(Vec::with_capacity(capacity));
        self.account.view.encode(&mut payload);
        self.account.spend.encode(&mut payload);
        (self.sessions.len() as u32).encode(&mut payload);
        for session in self.sessions.values() {
            session.save(&mut payload);
        }
        cipher
            .encrypt_in_place((&nonce).into(), MAGIC, &mut *payload)
            .map_err(|_| Error("wallet encryption failed"))?;
        let mut out = MAGIC.to_vec();
        salt.encode(&mut out);
        nonce.encode(&mut out);
        out.extend_from_slice(&payload);
        require(out.len() <= MAX_VAULT, "wallet file too large")?;
        Ok(out)
    }

    pub fn decrypt(bytes: &[u8], password: &[u8]) -> Result<Self> {
        require(bytes.len() <= MAX_VAULT, "wallet file too large")?;
        let mut header = Reader::new(bytes);
        require(header.take(8)? == MAGIC, "invalid wallet file")?;
        let salt = header.array::<16>()?;
        let nonce = header.array::<24>()?;
        let mut payload = Zeroizing::new(header.take(header.remaining())?.to_vec());
        cipher(password, &salt)?
            .decrypt_in_place((&nonce).into(), MAGIC, &mut *payload)
            .map_err(|_| Error("wallet authentication failed"))?;
        let mut input = Reader::new(&payload);
        let account = Account {
            view: Scalar::decode(&mut input)?,
            spend: Scalar::decode(&mut input)?,
        };
        require(
            account.spend != Scalar::ZERO
                && account.view != Scalar::ZERO
                && account.spend != account.view,
            "invalid wallet keys",
        )?;
        let mut sessions = BTreeMap::new();
        let count = u32::decode(&mut input)? as usize;
        require(count <= MAX_SESSIONS, "too many saved swaps")?;
        for _ in 0..count {
            let session = Session::load(&mut input, account.address())?;
            require(
                sessions.insert(session.id(), session).is_none(),
                "duplicate saved swap",
            )?;
        }
        require(input.remaining() == 0, "trailing wallet data")?;
        Ok(Self {
            account,
            sessions,
            work_level: Default::default(),
        })
    }

    pub fn save_new(&self, path: &Path, password: &[u8]) -> Result<()> {
        let bytes = self.encrypt(password)?;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(path)
            .map_err(|_| Error("cannot create new wallet file"))?;
        file.write_all(&bytes)
            .and_then(|_| file.sync_all())
            .map_err(|_| Error("wallet write failed"))
    }
}
