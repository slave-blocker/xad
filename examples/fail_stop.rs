//! A disposable in-memory example. No node, sockets or wallet files.
use rand_core::OsRng;
use std::{sync::Arc, time::Instant};
use xad::codec::{Decode, Encode};
use xad::protocol::{MINER_SHARE, OutputId, Strand};
use xad::transaction::fail_stop::{Book, Envelope, Invoice, Parameters, Receiver};
use xad::{Error, RING_SIZE, Result};

fn pay(
    label: &str,
    book: &mut Book,
    payer: &mut Receiver,
    id: OutputId,
    targets: &[(Invoice, u64)],
    fee: u64,
) -> Result<Vec<OutputId>> {
    let start = Instant::now();
    let payment = payer.pay(book, id, targets, fee, &mut OsRng)?;
    let wire = payment.bytes();
    let built = start.elapsed();
    let start = Instant::now();
    let public = Envelope::from_bytes(&wire)?;
    let ids = book.accept(&public)?;
    let accepted = start.elapsed();
    assert!(payer.inspect(&public).is_none());
    println!(
        "{label}   {} bytes   build {:.2?}   decode and accept {:.2?}",
        wire.len(),
        built,
        accepted
    );
    Ok(ids)
}

fn main() -> Result<()> {
    let wire = Parameters::generate(&mut OsRng).bytes();
    let parameters = Arc::new(Parameters::from_bytes(&wire)?);
    let mut payer = Receiver::new(&mut OsRng);
    let invoices: [Invoice; RING_SIZE] = std::array::from_fn(|i| {
        if i == 0 {
            payer.invoice()
        } else {
            Receiver::new(&mut OsRng).invoice()
        }
    });
    let mut book = Book::bootstrap(parameters, Strand::new(0)?, &invoices, &mut OsRng)?;
    println!("Shared parameters   {} bytes", wire.len());
    println!("One-use invoice     {} bytes", invoices[0].bytes().len());
    let mut buyer = Receiver::new(&mut OsRng);
    let change = Receiver::new(&mut OsRng);
    let amount = MINER_SHARE - 103;
    let targets = [(buyer.invoice(), amount), (change.invoice(), 100)];
    let ids = pay(
        "Reward split",
        &mut book,
        &mut payer,
        OutputId {
            height: 1,
            index: 0,
        },
        &targets,
        3,
    )?;
    let paid = ids
        .into_iter()
        .find(|&id| buyer.received(&book, id) == Ok(amount))
        .ok_or(Error("buyer did not receive expected payment"))?;
    book.advance_to(71)?;
    let mut next = Receiver::new(&mut OsRng);
    let transfer = [(next.invoice(), amount)];
    let id = pay("Transfer", &mut book, &mut buyer, paid, &transfer, 0)?[0];
    assert_eq!(next.received(&book, id)?, amount);
    book.advance_to(81)?;
    let first = Receiver::new(&mut OsRng);
    let second = Receiver::new(&mut OsRng);
    let targets = [(first.invoice(), amount - 51), (second.invoice(), 50)];
    let ids = pay("Mixed-ring split", &mut book, &mut next, id, &targets, 1)?;
    assert!(
        ids.iter()
            .any(|&id| first.received(&book, id) == Ok(amount - 51))
    );
    assert!(ids.iter().any(|&id| second.received(&book, id) == Ok(50)));
    println!("All receipts checked   {} fee atoms", book.fees());
    Ok(())
}
