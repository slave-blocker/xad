"""List explicit theorem statements in the proof sources, excluding harnesses.

This recognizes the namespace style used here. Replay.lean independently
checks that every listed name is a theorem in the replayed environment.
"""
from pathlib import Path
import re
import sys

root = Path(__file__).resolve().parent
folders = ('.', 'Families', 'Availability', 'Exposure', 'Capacity')
files = [p for d in folders for p in sorted((root / d).glob('*.lean'))
         if p.name not in {'Replay.lean', 'Trials.lean'}]
names = {}
counts = {d: 0 for d in folders}
for path in files:
    scopes = []
    for line, raw in enumerate(path.read_text().splitlines(), 1):
        if raw.startswith('namespace '):
            scopes.append(raw.split()[1])
        elif raw.startswith('end '):
            assert scopes.pop() == raw.split()[1], path
        elif raw.startswith('theorem '):
            ident = raw.split()[1]
            assert re.fullmatch(r"[A-Za-z0-9_'.]+", ident), ident
            name = '.'.join([*scopes, ident])
            assert name.startswith('Renewal.') and name not in names, name
            names[name] = f'{path.relative_to(root)}:{line}'
            counts[str(path.parent.relative_to(root))] += 1
    assert not scopes, path

index = ''.join(f'{name}\t{at}\n' for name, at in names.items())
if sys.argv[1:] == ['--print']:
    sys.stdout.write(index)
elif sys.argv[1:]:
    raise SystemExit('Use inventory.py [--print]')
else:
    if (root / 'theorems.tsv').read_text() != index:
        raise SystemExit('The theorem index disagrees with the source files.')
    print(f'{len(names)} explicit theorems across {len(files)} local proof files.')
    reserved = sum(name.startswith("Renewal.Reservation.") for name in names)
    recovery = sum(name.startswith("Renewal.Recovery.") for name in names)
    recurring = sum(name.startswith("Renewal.Recurring.") for name in names)
    v15 = sum(name.startswith("Renewal.V15.") for name in names)
    print(f'Initial inference {counts["."] + counts["Families"] - reserved - recovery - recurring - v15}, '
          f'availability {counts["Availability"]}, overlapping rings {counts["Exposure"]}, reservations {reserved}, wallet recovery {recovery}, recurring budgets {recurring}, v15 {v15}, capacity {counts["Capacity"]}.')
