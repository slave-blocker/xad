"""Replay signed payments with test-only digit schedules and optional selector setup."""

import argparse
import os
from pathlib import Path
import re
import subprocess
import tempfile


HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
COMPACT = "src/transaction/fail_stop/funding/compact"
SELECTOR = "src/transaction/fail_stop/funding/link/compact"

# Map v14 fixture bytes to measured trial sizes. Keep these assertions
# independent of the trial encoder, including the uncompressed proof.
SIZES = {
    # signed
    11_224: 10_985, 16_039: 15_087, 15_287: 15_049, 20_103: 19_150,
    # statement
    10_234: 9_995, 15_049: 14_097, 13_307: 13_069, 18_123: 17_170,
    # raw conservation
    8_784: 8_544, 13_200: 12_240, 11_664: 11_424, 16_080: 15_120,
    # packed conservation
    8_728: 8_489, 13_114: 12_162, 11_590: 11_352, 15_977: 15_024,
    # swap proof, claim, refund and 64-member renewal
    4_960: 4_722, 7_480: 7_242, 7_448: 7_210, 712_248: 696_952,
}
PREPARED = {
    **SIZES,
    11_224: 10_794, 16_039: 14_896, 15_287: 14_857, 20_103: 18_959,
    10_234: 9_804, 15_049: 13_906, 13_307: 12_877, 18_123: 16_979,
    8_784: 8_352, 13_200: 12_048, 11_664: 11_232, 16_080: 14_928,
    8_728: 8_298, 13_114: 11_971, 11_590: 11_160, 15_977: 14_833,
    3_888: 3_696, 712_248: 684_728,
}
TERNARY = {
    **PREPARED,
    11_224: 10_652, 15_287: 14_715,
    10_234: 9_662, 13_307: 12_735,
    8_784: 8_208, 11_664: 11_088,
    8_728: 8_156, 11_590: 11_018,
    4_960: 4_580, 7_480: 7_100, 7_448: 7_068, 712_248: 675_640,
}
FIXTURES = {
    "src/transaction/wire.rs", "src/transaction/tests/privacy.rs",
    "src/transaction/work.rs", "src/transaction/renewal/tests.rs",
    "src/transaction/tests.rs", "src/node/payment_tests.rs",
    "src/node/funding/tests.rs", "src/node/admission/tests.rs",
}


def once(text, old, new):
    if text.count(old) != 1:
        raise ValueError(f"expected exactly one occurrence of {old!r}")
    return text.replace(old, new)


def section(text, start, end, new):
    i = text.index(start)
    j = text.index(end, i + len(start))
    return once(text, text[i:j], new)


def trial_source(path, text, mode):
    prepared = mode != "digits"
    version, sizes = {"digits": (252, SIZES), "prepared": (251, PREPARED),
                      "ternary": (250, TERNARY)}[mode]
    flag = 'feature = "experimental-v15"'
    if path == COMPACT + "/digits.rs":
        text = section(text, "fn schedule(", "fn choose(", (HERE / "trial.rs").read_text() + "\n")
        text = text[:text.index("#[cfg(test)]\nfn write_candidate")]
        text = once(text, "let raw = spec.bytes;", "let raw = &Keys::setup(spec, &mut rand_core::OsRng);")
        return text.replace(flag, "test")
    if path == COMPACT + "/digits/single.rs":
        if mode != "ternary":
            return (HERE / "schedule.rs").read_text()
        return once(text, "parameters::SINGLE", "&[0; 26_352]") + "\n" + (HERE / "ternary.rs").read_text()
    if path == COMPACT + "/digits/split.rs":
        return once(text, "parameters::SPLIT", "&[0; 74_016]")
    if prepared and path == SELECTOR + ".rs":
        return once(once(text.replace(flag, "test"), "3456", "3696"), "6336", "6576")
    if prepared and path == SELECTOR + "/tables.rs":
        return (HERE / "prepared.rs").read_text() + "\n" + text[text.index("#[test]\nfn every_position"):]
    if prepared and path == COMPACT + "/packed.rs":
        return once(text.replace(flag, "test"), "self.g1(2);\n            self.g2(2);",
                    "self.g1(3);\n            self.g2(4);")
    if path == "src/transaction.rs":
        return section(text, "const VERSION: u8", "pub(crate) const fn by_version",
                       f"const VERSION: u8 = {version};\n\n")
    if path == "src/node/funding/tests.rs":
        text = once(text, "by_version(14, 15)", str(version))
        check = "assert_eq!(bytes.len(), wire_bytes);"
        text = once(text, check, check + """
        eprintln!("trial {n}->{m} signed={} proof={}", bytes.len(), copy.conservation_bytes());""")
    if path == "src/node/admission/tests.rs":
        fee = (sizes[712_248] + 16383) // 16384
        text = once(text, "by_version(44, 41) as u64", str(fee))
    if path == "src/transaction/tests/privacy.rs":
        single = 384 if mode == "ternary" else 240
        text = section(text, "let proof_savings =", "    assert_eq!(",
                       f"let proof_savings = {192 if prepared else 0} + "
                       f"if tx.outputs().len() == 1 {{ {single} }} else {{ 960 }};\n")
    if path in FIXTURES:
        literals = {f"{a:_}": f"{b:_}" for a, b in sizes.items()}
        text = re.sub(r"\b[\d_]+\b", lambda m: literals.get(m[0], m[0]), text)
    return text


def stage(mode):
    target = ROOT / "target"
    target.mkdir(exist_ok=True)
    temp = Path(tempfile.mkdtemp(prefix="tx-sizes-", dir=target))
    (temp / "target").mkdir()
    files = [ROOT / name for name in ("Cargo.toml", "Cargo.lock", "build.rs")]
    for folder in ("src", "examples"):
        files.extend((ROOT / folder).rglob("*.rs"))
    files.extend(ROOT / name for name in (
        "src/transaction/fail_stop/funding.bin",
        "tests/paid/fixture.rs", "tests/paid/slaves/batch.blocks",
        "tests/paid/slaves/twenty.packet",
    ))
    for src in files:
        path = src.relative_to(ROOT).as_posix()
        dest = temp / path
        dest.parent.mkdir(parents=True, exist_ok=True)
        with dest.open("xb") as out:
            if src.suffix == ".rs":
                out.write(trial_source(path, src.read_text(), mode).encode())
            else:
                out.write(src.read_bytes())
    if (ROOT / "build/sysroot").is_dir():
        (temp / "build").mkdir()
        (temp / "build/sysroot").symlink_to(ROOT / "build/sysroot", target_is_directory=True)
    return temp


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--full", action="store_true", help="run the release library suite")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--prepared", dest="mode", action="store_const", const="prepared",
                      help="also prepare selector bases")
    mode.add_argument("--ternary", dest="mode", action="store_const", const="ternary",
                      help="prepared selector and balanced ternary digits for one output")
    parser.set_defaults(mode="digits")
    args = parser.parse_args()
    folder = stage(args.mode)
    print(f"Test-only source tree at {folder}", flush=True)
    env = os.environ.copy()
    env.setdefault("CARGO_TARGET_DIR", str(ROOT / "target" / "trial-build"))
    env.setdefault("CARGO_BUILD_JOBS", "2")
    env.setdefault("RUST_TEST_THREADS", "2")
    cmd = ["cargo", "test", "--release", "--locked", "--offline", "--lib",
           "--features", "experimental-fail-stop,zerosync-prover", "--", "--nocapture", "--include-ignored", "--skip", "benchmark"]
    if not args.full:
        cmd += ["trial_", "link::compact::", "compact::digits::", "compact::packed", "transaction::references",
                "transaction::tests::privacy", "ordinary_range_includes_one_atom",
                "reduced_private_receipt_requires_both_remainder_and_credit_proofs",
                "compact_payments_include_their_proofs_in_slaves", "payment_and_swap_settlement"]
    subprocess.run(cmd, check=True, cwd=folder, env=env)


if __name__ == "__main__":
    main()
