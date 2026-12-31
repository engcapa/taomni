"""Sign a fresh local Linux QA input set before running the cold-start matrix."""
import argparse
import os
from pathlib import Path

import matrix


if __name__ == "__main__":
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("tree", "proof", "driver"):
        parser.add_argument("--" + name, required=True, type=Path)
    parser.add_argument("--topology", choices=("direct", "host"), required=True)
    args = parser.parse_args()
    tree = matrix.verify(args.proof, args.tree)
    source = matrix.revision()
    data = matrix.binding.expected(args.proof, source, tree, matrix.driver_manifest(args.driver), args.topology)
    pin = matrix.binding.create(args.proof, data)
    matrix.binding.verify(args.proof, pin, source, tree, args.topology)
    print(pin)
