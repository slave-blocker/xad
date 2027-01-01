"""Sequential, offline build from the local reference tree."""
import os
from pathlib import Path
import subprocess
import sys

REV = "06769b62127e3103b0c22531adfbf21caa38c485"
OUT = Path(os.environ["LEAN_PATH"])
LEAN = ["lean", "-j1", "-t0", "-M", "1536", "-DwarningAsError=true"]
ROOTS = ["Core", "Xad.Observation", "Availability.Information", "Capacity.Room", "Progress"]


def git(*args):
    return subprocess.check_output(["git", *args], text=True)


def sources():
    paths = {}
    for folder in ["serial-conservation/Xad", "ordinal-serials", "renewal-inference",
                   "pool-independence"]:
        files = git("ls-tree", "-r", "--name-only", "--full-tree", REV,
                    f":(top)research/{folder}").splitlines()
        for path in files:
            if not path.endswith(".lean"):
                continue
            name = path.split("/", 2)[2][:-5].replace("/", ".")
            if folder == "pool-independence" and name != "Core":
                continue
            paths[name] = path
    return paths


def compile_module(name):
    file = name.replace(".", "/")
    subprocess.run([*LEAN, "-o", file + ".olean", file + ".lean"], cwd=OUT, check=True)


def references():
    paths = sources()
    done = {"Std"}

    def visit(name):
        if name in done:
            return
        body = git("show", REV + ":" + paths[name])
        for line in body.splitlines():
            if line.startswith("import "):
                visit(line.split()[1])
        dest = OUT / (name.replace(".", "/") + ".lean")
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_text(body)
        compile_module(name)
        done.add(name)

    for name in ROOTS:
        visit(name)
    print(f"Checked {len(done)-1} imported modules at {REV}", flush=True)


if __name__ == "__main__":
    references()
    if "--references" not in sys.argv:
        for module in ["Visibility", "ReplaySets", "Groups", "Boundary", "Trials",
                       "Constraints", "Ceilings", "Precision"]:
            print("Checking", module, flush=True)
            file = module + ".lean"
            (OUT / file).write_bytes(Path(file).read_bytes())
            compile_module(module)
        subprocess.run([*LEAN, "--run", "Audit.lean"], check=True)
        subprocess.run([sys.executable, "-B", "check.py"], check=True)
        subprocess.run([sys.executable, "-B", "precision.py"], check=True)
