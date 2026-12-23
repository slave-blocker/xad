use super::*;
use crate::protocol::{FIRST_PAYMENT_INDEX, INITIAL_SUBSIDY, MINER_SHARE, RETAIN};
use rand_core::OsRng;
use std::sync::{Arc, LazyLock};

static PARAMETERS: LazyLock<Arc<Parameters>> =
    LazyLock::new(|| Arc::new(Parameters::generate(&mut OsRng)));

pub(super) fn bootstrap(slot: usize) -> (Book, Receiver, OutputId) {
    let owner = Receiver::new(&mut OsRng);
    let invoices = std::array::from_fn(|i| {
        if i == slot {
            owner.invoice()
        } else {
            Receiver::new(&mut OsRng).invoice()
        }
    });
    let strand = Strand::new(3).unwrap();
    let book = Book::bootstrap(PARAMETERS.clone(), strand, &invoices, &mut OsRng).unwrap();
    let id = OutputId {
        height: 1,
        index: slot as u32,
    };
    assert_eq!(owner.received(&book, id), Ok(MINER_SHARE));
    (book, owner, id)
}

#[test]
fn split_and_spend_an_independent_receipt() {
    let (mut book, mut owner, id) = bootstrap(15);
    let mut other = book.clone();
    other.parameters = Arc::new(Parameters::from_bytes(&book.parameters.bytes()).unwrap());
    let mut buyer = Receiver::new(&mut OsRng);
    let change = Receiver::new(&mut OsRng);
    let value = MINER_SHARE - 123;
    let invoice = buyer.invoice().bytes();
    assert_eq!(invoice.len(), 632);
    let targets = [
        (Invoice::from_bytes(&invoice).unwrap(), value),
        (change.invoice(), 120),
    ];
    let payment = owner.pay(&book, id, &targets, 3, &mut OsRng).unwrap();
    assert!(owner.pay(&book, id, &targets, 3, &mut OsRng).is_err());
    let bytes = payment.bytes();
    assert_eq!(payment.signature.bytes().len(), 936);
    assert_eq!(payment.body.range.bytes().len(), 1041);
    assert_eq!(payment.selection.bytes().len(), 7104);
    // The four-place miner share reduces the exact factor degrees.
    assert_eq!(bytes.len(), 17083);
    assert!(Transaction::from_bytes(&bytes).is_err());
    assert!(Envelope::from_bytes(&bytes[..bytes.len() - 936]).is_err());
    let public = Envelope::from_bytes(&bytes).unwrap();
    assert_eq!(public.bytes(), bytes);
    assert!(owner.inspect(&public).is_none());
    assert!(buyer.inspect(&public).is_none());
    let ids = book.accept(&public).unwrap();
    assert_eq!(other.accept(&payment).unwrap(), ids);
    assert_eq!(book.fees(), 3);
    assert_eq!(book.remaining(), INITIAL_SUBSIDY - 3);
    assert!(book.accept(&payment).is_err());
    assert_eq!(book.fees(), 3);
    assert_eq!(ids[0].index, FIRST_PAYMENT_INDEX);
    let paid = *ids
        .iter()
        .find(|&&id| buyer.received(&book, id) == Ok(value))
        .unwrap();
    let back = *ids
        .iter()
        .find(|&&id| change.received(&book, id) == Ok(120))
        .unwrap();
    assert_ne!(paid, back);
    assert!(buyer.received(&book, back).is_err());
    let next = Receiver::new(&mut OsRng);
    let target = [(next.invoice(), value)];
    assert!(buyer.pay(&book, paid, &target, 0, &mut OsRng).is_err());
    book.advance_to(71).unwrap();
    let transfer = buyer.pay(&book, paid, &target, 0, &mut OsRng).unwrap();
    let bytes = transfer.bytes();
    assert_eq!(bytes.len(), 9991);
    let forwarded = Envelope::from_bytes(&bytes).unwrap();
    let new_id = book.accept(&forwarded).unwrap()[0];
    assert_eq!(next.received(&book, new_id), Ok(value));
    assert_eq!(book.fees(), 3);
    assert!(book.advance_to(RETAIN + 1).is_err());
}

#[test]
fn tampering_and_replay_leave_the_book_unchanged() {
    let (mut book, mut owner, id) = bootstrap(0);
    let buyer = Receiver::new(&mut OsRng);
    let targets = [(buyer.invoice(), MINER_SHARE)];
    assert!(owner.pay(&book, id, &targets, 1, &mut OsRng).is_err());
    let good = owner.pay(&book, id, &targets, 0, &mut OsRng).unwrap();
    let bytes = good.bytes();
    for n in [0, 4, 50, bytes.len() - 1] {
        assert!(Envelope::from_bytes(&bytes[..n]).is_err());
    }
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert!(Envelope::from_bytes(&trailing).is_err());
    // A mathematically different but canonically encoded CLSAG scalar
    // leaves all other data unchanged. The signature must still be checked.
    let mut invalid_signature = bytes.clone();
    let last = invalid_signature.len() - WIDTH;
    let previous = Scalar::from_bytes(&invalid_signature[last..]).unwrap();
    invalid_signature[last..].copy_from_slice(&(previous + Scalar::ONE).bytes());
    let changed = Envelope::from_bytes(&invalid_signature).unwrap();
    assert_eq!(
        book.accept(&changed).unwrap_err(),
        Error("invalid CLSAG signature")
    );
    let mut bad = good.clone();
    bad.body.outputs[0].tag[2] += G2::generator();
    assert!(book.accept(&bad).is_err());
    let mut bad = good.clone();
    bad.body.ids.swap(0, 1);
    assert!(book.accept(&bad).is_err());
    let mut bad = good.clone();
    bad.body.fee = 1;
    assert!(book.accept(&bad).is_err());
    let mut bad = good.clone();
    bad.response = buyer.respond(&good.body.bytes());
    assert!(book.accept(&bad).is_err());
    assert!(owner.inspect(&bad).is_none());
    assert!(book.halt_proof().is_none());
    assert_eq!(book.fees(), 0);
    let id = book.accept(&good).unwrap()[0];
    assert_eq!(id.index, FIRST_PAYMENT_INDEX);
    assert_eq!(buyer.received(&book, id), Ok(MINER_SHARE));
    assert!(book.accept(&good).is_err());
}

#[test]
fn verify_the_supplement_without_relying_on_clsag() {
    let (book, mut owner, id) = bootstrap(6);
    let buyer = Receiver::new(&mut OsRng);
    let payment = owner
        .pay(&book, id, &[(buyer.invoice(), MINER_SHARE)], 0, &mut OsRng)
        .unwrap();
    let tx = &payment.body;
    let c = evidence::challenge(&payment.body.bytes());
    let (matrix, rows) = invoice::equations(&book, tx, c, payment.response).unwrap();
    let verify = |rows: &invoice::Rows| {
        payment
            .selection
            .verify(&PARAMETERS.selection, &matrix, rows)
    };
    verify(&rows).unwrap();
    for i in 0..6 {
        let mut wrong = rows;
        wrong[6][i] += G2::generator();
        assert!(verify(&wrong).is_err(), "row {i}");
    }
    let mut wrong_order = rows;
    wrong_order.swap(6, 7);
    assert!(verify(&wrong_order).is_err());
    let (matrix, rows) = invoice::equations(&book, tx, c + Fr::one(), payment.response).unwrap();
    assert!(
        payment
            .selection
            .verify(&PARAMETERS.selection, &matrix, &rows)
            .is_err()
    );
}

#[test]
fn false_evidence_does_not_halt() {
    let (mut book, _, _) = bootstrap(5);
    for kind in [0, 1] {
        let mut bytes = vec![0; 129];
        bytes[0] = kind;
        let copy = Certificate::from_bytes(&bytes).unwrap();
        assert_eq!(copy.bytes(), bytes);
        assert!(book.report(copy).is_err());
        bytes[65] = 1;
        assert!(
            book.report(Certificate::from_bytes(&bytes).unwrap())
                .is_err()
        );
        assert!(book.halt_proof().is_none());
    }
    assert!(Certificate::from_bytes(&[2; 129]).is_err());
    assert!(Certificate::from_bytes(&[0; 128]).is_err());
    let mut malformed = [0; 129];
    malformed[1..33].fill(0xff);
    assert!(Certificate::from_bytes(&malformed).is_err());
}

#[test]
fn mixed_ring_split_keeps_both_amount_proofs() {
    let (mut book, mut owner, id) = bootstrap(8);
    let mut buyer = Receiver::new(&mut OsRng);
    let start = owner
        .pay(&book, id, &[(buyer.invoice(), MINER_SHARE)], 0, &mut OsRng)
        .unwrap();
    assert_eq!(start.bytes().len(), 9983);
    let input = book.accept(&start).unwrap()[0];
    book.advance_to(71).unwrap();
    let a = Receiver::new(&mut OsRng);
    let b = Receiver::new(&mut OsRng);
    let targets = [(a.invoice(), 0), (b.invoice(), MINER_SHARE - 1)];
    let split = buyer.pay(&book, input, &targets, 1, &mut OsRng).unwrap();
    assert!(split.body.ids.contains(&input));
    assert!(
        split
            .body
            .outputs
            .iter()
            .all(|payment| matches!(payment.bound, Bound::Range(_)))
    );
    assert_eq!(split.bytes().len(), 23235);
    let public = Envelope::from_bytes(&split.bytes()).unwrap();
    let ids = book.accept(&public).unwrap();
    assert!(ids.iter().any(|&id| a.received(&book, id) == Ok(0)));
    assert!(
        ids.iter()
            .any(|&id| b.received(&book, id) == Ok(MINER_SHARE - 1))
    );
}

#[test]
fn parameter_import_checks_both_projection_columns() {
    let wire = PARAMETERS.bytes();
    assert_eq!(wire.len(), 13636);
    let imported = Parameters::from_bytes(&wire).unwrap();
    assert_eq!(imported.bytes(), wire);
    let mut invalid = wire.clone();
    let left = G1::from_bytes(&invalid[4..52]).unwrap();
    invalid[4..52].copy_from_slice(&(left + G1::generator()).bytes());
    assert!(Parameters::from_bytes(&invalid).is_err());
    let mut invalid = wire;
    let start = 4 + 2 * 51 * 48 + 2 * 96;
    let right = G2::from_bytes(&invalid[start..start + 96]).unwrap();
    invalid[start..start + 96].copy_from_slice(&(right + G2::generator()).bytes());
    assert!(Parameters::from_bytes(&invalid).is_err());
}

#[test]
fn packed_range_includes_full_unsigned_boundary_and_rejects_changes() {
    let params = &PARAMETERS.range;
    let domain = Domain::new(u64::MAX);
    let masks = [scalar(&mut OsRng), scalar(&mut OsRng)];
    let range = PackedRange::prove(params, domain, u64::MAX, masks, &mut OsRng);
    assert_eq!(range.amount(), params.amount(u64::MAX, &masks));
    let mut wire = range.bytes();
    assert_eq!(wire.len(), 19440);
    let decoded = PackedRange::read(&mut Reader::new(&wire), domain).unwrap();
    decoded.verify(params, domain).unwrap();
    assert!(decoded.verify(params, Domain::new(u64::MAX - 1)).is_err());
    let point = G1::from_bytes(&wire[..48]).unwrap();
    wire[..48].copy_from_slice(&(point + G1::generator()).bytes());
    let invalid = PackedRange::read(&mut Reader::new(&wire), domain).unwrap();
    assert!(invalid.verify(params, domain).is_err());
}

#[test]
fn empty_value_interval_is_checked() {
    let setup = &PARAMETERS.range;
    let interval = Domain::new(0);
    let masks = [scalar(&mut OsRng), scalar(&mut OsRng)];
    let proof = PackedRange::prove(setup, interval, 0, masks, &mut OsRng);
    assert_eq!(proof.amount(), setup.amount(0, &masks));
    proof.verify(setup, interval).unwrap();
}
