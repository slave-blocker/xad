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

pub(super) const DATA_DIR: &str = ".xad-expiry/master-pools-v19-tx16";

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

// A failed write must not leave a partial file that blocks a retry.
// Only clean up a file that this call created exclusively.
fn write_new(path: &Path, write: impl FnOnce(File) -> Result<()>) -> Result<()> {
    let file = create(path)?;
    if let Err(error) = write(file) {
        let _ = fs::remove_file(path);
        return Err(error);
    }
    Ok(())
}

fn write_proof(path: &Path, bytes: &[u8]) -> Result<()> {
    write_new(path, |mut file| {
        file.write_all(bytes)
            .and_then(|_| file.sync_all())
            .map_err(|_| Error("ZeroSync packet write failed"))
    })
}

pub fn export_checkpoint(name: &str, proof: &xad::zerosync::Checkpoint) -> Result<()> {
    write_proof(
        &path("zerosync", name)?.with_extension("packet"),
        proof.as_bytes(),
    )
}

pub fn import_checkpoint(name: &str) -> Result<Vec<u8>> {
    read(
        &path("zerosync", name)?.with_extension("packet"),
        xad::zerosync::MAX_PACKET_BYTES as u64,
    )
}

#[cfg(feature = "zerosync-prover")]
pub fn conservation_target(name: &str) -> Result<PathBuf> {
    // Check before a costly CPU job. The final write still uses create_new.
    let target = path("zerosync", name)?.with_extension("audit");
    match target.symlink_metadata() {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(target),
        _ => Err(Error("cannot create conservation file, use a fresh name")),
    }
}

#[cfg(feature = "zerosync-prover")]
pub fn export_conservation(name: &str, proof: &[u8]) -> Result<()> {
    write_proof(&conservation_target(name)?, proof)
}

#[cfg(feature = "zerosync-prover")]
pub fn import_conservation(name: &str) -> Result<Vec<u8>> {
    read(
        &path("zerosync", name)?.with_extension("audit"),
        xad::zerosync::MAX_PACKET_BYTES as u64,
    )
}

#[cfg(feature = "zerosync-prover")]
pub fn guest() -> Result<Vec<u8>> {
    let guest = std::env::var_os("XAD_ZEROSYNC_GUEST")
        .ok_or(Error("start the console with ./zerosync/run.sh shell"))?;
    read(Path::new(&guest), 16 * 1024 * 1024)
}

fn save_snapshot(location: &Path, node: &Node) -> Result<()> {
    write_new(&location.with_extension("chain"), |file| {
        let mut chain = BufWriter::new(file);
        let pins = node.snapshot(&mut chain)?;
        chain
            .flush()
            .and_then(|_| chain.get_ref().sync_all())
            .map_err(|_| Error("snapshot flush failed"))?;
        write_new(&location.with_extension("pins"), |mut file| {
            file.write_all(&pins.bytes())
                .and_then(|_| file.sync_all())
                .map_err(|_| Error("pin write failed"))
        })
    })
}

pub fn save(name: &str, node: &Node) -> Result<()> {
    let location = path("nodes", name)?;
    save_snapshot(&location, node)?;
    // The optional receipt is separate from the native checkpoint and pins.
    if let Some(proof) = node.zerosync()
        && let Err(error) = write_proof(&location.with_extension("zerosync"), proof.as_bytes())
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
    let node = restore_checkpoint(node, &location.with_extension("zerosync"));
    Ok(node)
}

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
    // A numeric revision can contain pending swaps. Never silently replace it.
    let error = Error("cannot inspect wallet revisions");
    for entry in fs::read_dir(location.parent().ok_or(error)?).map_err(|_| error)? {
        let path = entry.map_err(|_| error)?.path();
        if path.file_stem() == location.file_name()
            && path
                .extension()
                .and_then(|n| n.to_str())
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        {
            return Err(Error("unsupported wallet revision, preserve the original"));
        }
    }
    Ok(None)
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

#[cfg(all(test, xad_local_tests))]
include!("../../tests/unit/app/files.rs");
