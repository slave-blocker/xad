//! The console accepts names, never arbitrary paths. Files are created
//! exclusively under the local development directory.
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use xad::block::Block;
use xad::codec::{Decode, Encode};
use xad::node::Node;
use xad::ticket::RandomX;
use xad::wallet::Wallet;
use xad::{Error, Pins, Result};
use zeroize::Zeroizing;

pub(super) const DATA_DIR: &str = if cfg!(feature = "paid-checkpoints") {
    ".xad-expiry/private-renewals-v15"
} else {
    ".xad-expiry/private-renewals-v15-unpaid"
};

fn directory(path: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    if let Err(e) = builder.create(path) {
        if e.kind() != std::io::ErrorKind::AlreadyExists {
            return Err(Error("cannot create data directory"));
        }
    }
    if !fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()) {
        return Err(Error("expected a local directory"));
    }
    Ok(())
}

fn path(group: &str, name: &str) -> Result<PathBuf> {
    if name.is_empty()
        || name.len() > 48
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
    {
        return Err(Error(
            "use a short name with letters, digits, underscores or dashes",
        ));
    }
    let mut base = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for component in Path::new(DATA_DIR) {
        base.push(component);
        directory(&base)?;
    }
    let folder = base.join(group);
    directory(&folder)?;
    Ok(folder.join(name))
}

fn create(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
        .open(path)
        .map_err(|_| Error("cannot create file, use a fresh name"))
}

fn open(path: &Path) -> Result<File> {
    if !fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) {
        return Err(Error("missing or non-regular file"));
    }
    File::open(path).map_err(|_| Error("cannot read file"))
}

fn read(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error("cannot read data"))?;
    if bytes.len() as u64 > limit {
        return Err(Error("file exceeds size limit"));
    }
    Ok(bytes)
}

pub fn import(name: &str) -> Result<Block> {
    Block::from_bytes(&read(&path("blocks", name)?, 32 * 1024 * 1024)?)
}

#[cfg(feature = "zerosync")]
fn write_checkpoint(path: &Path, proof: &xad::zerosync::Checkpoint) -> Result<()> {
    let mut file = create(path)?;
    file.write_all(proof.as_bytes())
        .and_then(|_| file.sync_all())
        .map_err(|_| Error("ZeroSync packet write failed"))
}

#[cfg(feature = "zerosync")]
pub fn export_checkpoint(name: &str, proof: &xad::zerosync::Checkpoint) -> Result<()> {
    write_checkpoint(&path("zerosync", name)?.with_extension("packet"), proof)
}

#[cfg(feature = "zerosync")]
pub fn import_checkpoint(name: &str) -> Result<Vec<u8>> {
    read(
        &path("zerosync", name)?.with_extension("packet"),
        xad::zerosync::MAX_PACKET_BYTES as u64,
    )
}

#[cfg(feature = "zerosync-prover")]
pub fn guest() -> Result<Vec<u8>> {
    let guest = std::env::var_os("XAD_ZEROSYNC_GUEST")
        .ok_or(Error("start the console with ./zerosync/run.sh shell"))?;
    read(Path::new(&guest), 16 * 1024 * 1024)
}

pub fn save(name: &str, node: &Node) -> Result<()> {
    let location = path("nodes", name)?;
    let mut file = BufWriter::new(create(&location.with_extension("chain"))?);
    let pins = node.snapshot(&mut file)?;
    file.flush()
        .and_then(|_| file.get_ref().sync_all())
        .map_err(|_| Error("snapshot flush failed"))?;
    let mut separate = create(&location.with_extension("pins"))?;
    separate
        .write_all(&pins.bytes())
        .and_then(|_| separate.sync_all())
        .map_err(|_| Error("pin write failed"))?;
    // The optional receipt is separate from the native checkpoint and pins.
    #[cfg(feature = "zerosync")]
    if let Some(proof) = node.zerosync()
        && let Err(error) = write_checkpoint(&location.with_extension("zerosync"), proof)
    {
        eprintln!("Node saved without its ZeroSync receipt ({error})");
    }
    Ok(())
}

pub fn restore(name: &str, engine: &mut RandomX, now: u64) -> Result<Node> {
    let location = path("nodes", name)?;
    let pins = Pins::from_bytes(&read(&location.with_extension("pins"), 544)?)?;
    let mut file = BufReader::new(open(&location.with_extension("chain"))?);
    let node = Node::restore(&mut file, &pins, engine, now)?;
    #[cfg(feature = "zerosync")]
    let node = restore_checkpoint(node, &location.with_extension("zerosync"));
    Ok(node)
}

#[cfg(feature = "zerosync")]
fn restore_checkpoint(mut node: Node, file: &Path) -> Node {
    if !matches!(file.try_exists(), Ok(false)) {
        let result = read(file, xad::zerosync::MAX_PACKET_BYTES as u64)
            .and_then(|packet| node.import_zerosync(&packet));
        if let Err(error) = result {
            eprintln!("Node restored. Ignored ZeroSync receipt ({error})");
        }
    }
    node
}

fn password() -> Result<Zeroizing<String>> {
    let value = std::env::var("XAD_WALLET_PASSWORD")
        .map_err(|_| Error("provide XAD_WALLET_PASSWORD in the process environment"))?;
    Ok(Zeroizing::new(value))
}

pub struct Unlocked {
    pub wallet: Wallet,
    location: PathBuf,
    expected: Option<xad::Hash>,
}

// A gap can hide later swap state. Refuse to silently resume an older
// revision or create an unrelated wallet under an existing name.
fn legacy_revision(location: &Path) -> Result<u64> {
    let error = Error("cannot inspect wallet revisions");
    let entries = fs::read_dir(location.parent().ok_or(error)?).map_err(|_| error)?;
    let mut latest = 0u64;
    let mut count = 0u64;
    for entry in entries {
        let file = entry.map_err(|_| error)?.path();
        if file.file_stem() != location.file_name() {
            continue;
        }
        let Some(suffix) = file.extension().and_then(|s| s.to_str()) else {
            continue;
        };
        let Ok(revision) = suffix.parse::<u64>() else {
            continue;
        };
        if revision == 0 || revision.to_string() != suffix {
            return Err(Error("invalid wallet revision"));
        }
        count += 1;
        latest = latest.max(revision);
    }
    if latest != count {
        return Err(Error("missing wallet revision"));
    }
    Ok(latest)
}

fn wallet_bytes(location: &Path) -> Result<Option<Vec<u8>>> {
    let head = location.with_extension("current");
    let limit = 16 * 1024 * 1024;
    if head
        .try_exists()
        .map_err(|_| Error("cannot check wallet"))?
    {
        return read(&head, limit).map(Some);
    }
    if location
        .with_extension("previous")
        .try_exists()
        .map_err(|_| Error("cannot check backup"))?
    {
        return Err(Error("missing current wallet, preserve the backup"));
    }
    let old = legacy_revision(location)?;
    if old == 0 {
        return Ok(None);
    }
    read(&location.with_extension(old.to_string()), limit).map(Some)
}

fn fingerprint(bytes: &[u8]) -> xad::Hash {
    use sha3::{Digest, Sha3_256};
    Sha3_256::digest(bytes).into()
}

impl Unlocked {
    pub fn new(name: &str) -> Result<Self> {
        let location = path("wallets", name)?;
        if wallet_bytes(&location)?.is_some() {
            return Err(Error("cannot create wallet, use a fresh name"));
        }
        let mut item = Self {
            wallet: Wallet::new(),
            location,
            expected: None,
        };
        item.save()?;
        Ok(item)
    }

    pub fn unlock(name: &str) -> Result<Self> {
        let location = path("wallets", name)?;
        let bytes = wallet_bytes(&location)?.ok_or(Error("unknown wallet"))?;
        let wallet = Wallet::decrypt(&bytes, password()?.as_bytes())?;
        Ok(Self {
            wallet,
            location,
            expected: Some(fingerprint(&bytes)),
        })
    }

    pub fn save(&mut self) -> Result<()> {
        let bytes = self.wallet.encrypt(password()?.as_bytes())?;
        self.publish(&bytes)
    }

    fn publish(&mut self, bytes: &[u8]) -> Result<()> {
        // Exclusive staging serializes writers. The old encrypted wallet
        // remains readable until a complete replacement is durable.
        let staged = self.location.with_extension("pending");
        let mut file = create(&staged)?;
        if let Err(error) = self.replace(&mut file, &staged, bytes) {
            let _ = fs::remove_file(&staged);
            return Err(error);
        }
        // After rename another writer can own .pending. Never remove it here.
        self.expected = Some(fingerprint(bytes));
        File::open(
            self.location
                .parent()
                .ok_or(Error("missing wallet directory"))?,
        )
        .and_then(|dir| dir.sync_all())
        .map_err(|_| Error("wallet update failed"))
    }

    fn replace(&self, file: &mut File, staged: &Path, bytes: &[u8]) -> Result<()> {
        let old = wallet_bytes(&self.location)?;
        if old.as_deref().map(fingerprint) != self.expected {
            return Err(Error("wallet changed on disk"));
        }
        let io = |_| Error("wallet update failed");
        file.write_all(bytes)
            .and_then(|_| file.sync_all())
            .map_err(io)?;
        let head = self.location.with_extension("current");
        if head.try_exists().map_err(io)? {
            let backup = self.location.with_extension("backup");
            fs::hard_link(&head, &backup).map_err(io)?;
            fs::rename(&backup, self.location.with_extension("previous")).map_err(io)?;
        }
        fs::rename(staged, &head).map_err(io)
    }
}

#[test]
fn sender_work_belongs_to_the_open_wallet() -> Result<()> {
    let mut console = super::Console::new()?;
    for name in ["sender", "other"] {
        console.wallets.insert(
            name.into(),
            Unlocked {
                wallet: Wallet::new(),
                location: PathBuf::new(),
                expected: None,
            },
        );
    }
    console.command(&["work", "sender"])?;
    assert_eq!(console.wallet("sender")?.work_level().level(), 0);
    console.command(&["work", "sender", "10"])?;
    assert_eq!(console.wallet("other")?.work_level().level(), 0);
    for level in ["11", "256", "-1"] {
        assert!(console.command(&["work", "sender", level]).is_err());
    }
    let sender = console.wallet("sender")?;
    assert_eq!(sender.work_level().level(), 10);
    let bytes = sender.encrypt(b"test")?;
    let reopened = Wallet::decrypt(&bytes, b"test")?;
    assert!(reopened.address() == sender.address());
    assert_eq!(reopened.work_level().level(), 0);
    Ok(())
}

#[test]
fn both_payment_commands_accept_an_address_without_opening_the_receiver() -> Result<()> {
    let mut console = super::Console::new()?;
    let sender = Unlocked {
        wallet: Wallet::new(),
        location: PathBuf::new(),
        expected: None,
    };
    console.wallets.insert("sender".into(), sender);
    let recipient = super::mining::hex(&Wallet::new().address().bytes());
    for command in ["pay", "pay-offline", "pay-funded"] {
        assert_eq!(
            console.command(&[command, "sender", "sender", "2", "100", "0"]),
            Err(Error("the fee must be at least one atom"))
        );
        let insufficient = Err(Error(
            "insufficient mature current-period funds in one transaction",
        ));
        assert_eq!(
            console.command(&[command, "sender", "sender", "2", "100"]),
            insufficient
        );
        for bid in ["2", "0.0015XAD"] {
            assert_eq!(
                console.command(&[command, "sender", "sender", "2", "100", bid]),
                insufficient
            );
        }
    }
    for command in ["pay", "pay-offline"] {
        // Both forms reach the sender's balance check on an empty ledger.
        for destination in [recipient.as_str(), "sender"] {
            assert_eq!(
                console.payments(&[command, "sender", destination, "2", "100", "1"]),
                Err(Error(
                    "insufficient mature current-period funds in one transaction"
                ))
            );
        }
        assert_eq!(
            console.payments(&[command, "sender", &recipient[2..], "2", "100", "1"]),
            Err(Error(
                "expected an open wallet name or a valid payment address"
            ))
        );
    }
    Ok(())
}

#[test]
fn wallet_replacement_keeps_one_backup_and_checks_the_writer() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join(format!("wallet-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let location = dir.join("sample");
    let mut active = Unlocked {
        wallet: Wallet::new(),
        location: location.clone(),
        expected: None,
    };
    active.publish(b"first").unwrap();
    let mut stale = Unlocked {
        wallet: Wallet::new(),
        location: location.clone(),
        expected: active.expected,
    };
    active.publish(b"second").unwrap();
    assert!(stale.publish(b"first").is_err());
    active.publish(b"third").unwrap();
    assert_eq!(wallet_bytes(&location).unwrap().unwrap(), b"third");
    let backup = location.with_extension("previous");
    assert_eq!(fs::read(&backup).unwrap(), b"second");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    fs::remove_file(location.with_extension("current")).unwrap();
    assert!(wallet_bytes(&location).is_err());
    fs::remove_file(backup).unwrap();
    fs::remove_dir(dir).unwrap();
}
