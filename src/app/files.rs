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
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join(".xad-expiry");
    directory(&base)?;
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
        .map_err(|_| Error("pin write failed"))
}

pub fn restore(name: &str, engine: &mut RandomX, now: u64) -> Result<Node> {
    let location = path("nodes", name)?;
    let pins = Pins::from_bytes(&read(&location.with_extension("pins"), 544)?)?;
    let mut file = BufReader::new(open(&location.with_extension("chain"))?);
    Node::restore(&mut file, &pins, engine, now)
}

fn password() -> Result<Zeroizing<String>> {
    let value = std::env::var("XAD_WALLET_PASSWORD")
        .map_err(|_| Error("provide XAD_WALLET_PASSWORD in the process environment"))?;
    Ok(Zeroizing::new(value))
}

pub struct Unlocked {
    pub wallet: Wallet,
    location: PathBuf,
    revision: u64,
}

// A gap can hide later swap state. Refuse to silently resume an older
// revision or create an unrelated wallet under an existing name.
fn latest_revision(location: &Path) -> Result<u64> {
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

impl Unlocked {
    pub fn new(name: &str) -> Result<Self> {
        let location = path("wallets", name)?;
        if latest_revision(&location)? != 0 {
            return Err(Error("cannot create wallet, use a fresh name"));
        }
        let mut item = Self {
            wallet: Wallet::new(),
            location,
            revision: 0,
        };
        item.save()?;
        Ok(item)
    }

    pub fn unlock(name: &str) -> Result<Self> {
        let location = path("wallets", name)?;
        let revision = latest_revision(&location)?;
        if revision == 0 {
            return Err(Error("unknown wallet"));
        }
        let bytes = read(
            &location.with_extension(revision.to_string()),
            16 * 1024 * 1024,
        )?;
        let wallet = Wallet::decrypt(&bytes, password()?.as_bytes())?;
        Ok(Self {
            wallet,
            location,
            revision,
        })
    }

    pub fn save(&mut self) -> Result<()> {
        if latest_revision(&self.location)? != self.revision {
            return Err(Error("wallet changed on disk"));
        }
        let next = self.revision + 1;
        self.wallet.save_new(
            &self.location.with_extension(next.to_string()),
            password()?.as_bytes(),
        )?;
        self.revision = next;
        Ok(())
    }
}
