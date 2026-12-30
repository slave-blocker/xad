// Exercise the shared single-output schedule with the earlier selector
// and freshly generated parameters at changes of the public remainder.
#[test]
fn trial_ternary_remainder_round_trips() -> Result<()> {
    let mut rng = rand_core::OsRng;
    for bound in [0, 1, 8, 9, 26, 27, 242, 243, 728, 729, CAPACITY] {
        let mut layout = packed::Layout::default();
        super::layout(&mut layout, 1, bound)?;
        let mask = nonzero(&mut rng);
        let credit = Binding::public(bound) + Binding::hidden([mask; 2]);
        let mut raw = vec![];
        keys(1)?.prove(&mut raw, &[(bound, mask)], bound, &mut rng)?;
        let restored = layout.unpack(&packed::pack(&raw)?)?;
        assert_eq!(restored, raw);
        let mut reader = Reader::new(&restored);
        keys(1)?.verify(&mut reader, &[credit], bound)?;
        assert_eq!(reader.remaining(), 0);
    }
    Ok(())
}
