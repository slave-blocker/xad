// Include only in the temporary copy of the digit module. Every test
// process prepares fresh public points, then uses the real importer.
#[cfg(not(test))]
compile_error!("This scratch tree is limited to library tests");

fn schedule(columns: usize) -> Result<&'static Schedule> {
    match columns {
        1 => Ok(&single::PARAMETERS),
        2 => Ok(&split::PARAMETERS),
        _ => Err(Error("invalid credit count")),
    }
}

pub(super) fn keys(columns: usize) -> Result<&'static Keys> {
    let spec = schedule(columns)?;
    Ok(spec.keys.get_or_init(|| {
        let raw = Keys::setup(spec, &mut rand_core::OsRng);
        assert_eq!(raw.len(), spec.bytes.len());
        Keys::read_setup(spec, &raw).expect("checked trial parameters")
    }))
}
