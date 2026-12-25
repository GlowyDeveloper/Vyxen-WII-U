#!/usr/bin/env python3

import os
import struct
import subprocess
import sys
from pathlib import Path

WARNING = '\033[93m'
FAIL = '\033[91m'
HEADER = '\033[95m'
OKGREEN = '\033[92m'
ENDC = '\033[0m'
EXAMPLES = [
    "ball-pit",
    "counter",
    "readme",
    "radio",
    "video-player",
]

ROOT = Path(__file__).resolve().parent
OUT = ROOT / "target/powerpc-cafe-nintendo/release"
TOOLS = Path(os.environ.get("DEVKITPRO", "/opt/devkitpro")) / "tools/bin"
SHT_RPL_IMPORTS = 0x80000002

def help():
    print()
    print(f"{HEADER}usage:{ENDC} build.py <command> <flags>")
    print()
    print(f"{HEADER}commands:{ENDC}")
    print(f"    {OKGREEN}clippy{ENDC}    checks for formatting issues")
    print(f"    {OKGREEN}check{ENDC}     checks for warnings and errors")
    print(f"    {OKGREEN}build{ENDC}     builds the project with linking issues fixed")
    print()
    print(f"{HEADER}flags:{ENDC}")
    print(f"{OKGREEN} -h --help{ENDC}    prints help message")
    print()

def clippy():
    if sys.argv.count("--help") >= 1 or sys.argv.count("-h") >= 1:
        print()
        print(f"{HEADER}usage:{ENDC} build.py clippy <flags>")
        print()
        print(f"{HEADER}flags:{ENDC}")
        print(f"{OKGREEN}    --dry{ENDC}     doesn't run anything")
        print(f"{OKGREEN} -h --help{ENDC}    prints help message")
        print()

    if sys.argv.count("--dry") >= 1:
        print("Aborting for dry run")
        return 0

    try:
        print(f"{HEADER}cargo +nightly clippy -Zjson-target-spec --all-features -- -D warnings{ENDC}")
        subprocess.run(
            ["cargo", "+nightly", "clippy", "-Zjson-target-spec", "--all-features", "--", "-D", "warnings"],
            check=True,
            stdout=None,
            stderr=subprocess.PIPE,
            text=True,
        )
    except subprocess.CalledProcessError as e:
        error = e.stderr or ""
        
        print(e)
        print(error)
        
        return 1

    print(f"{OKGREEN}No issues{ENDC}")
    return 0

def check():
    if sys.argv.count("--help") >= 1 or sys.argv.count("-h") >= 1:
        print()
        print(f"{HEADER}usage:{ENDC} build.py check <flags>")
        print()
        print(f"{HEADER}flags:{ENDC}")
        print(f"{OKGREEN}    --dry{ENDC}     doesn't run anything")
        print(f"{OKGREEN} -h --help{ENDC}    prints help message")
        print()

    if sys.argv.count("--dry") >= 1:
        print("Aborting for dry run")
        return 0

    try:
        print(f"{HEADER}cargo +nightly check -Zjson-target-spec --all-features{ENDC}")
        subprocess.run(
            ["cargo", "+nightly", "check", "-Zjson-target-spec", "--all-features"],
            check=True,
            stdout=None,
            stderr=subprocess.PIPE,
            text=True,
        )
    except subprocess.CalledProcessError as e:
        error = e.stderr or ""
        print(e)
        print(error)
        return 1

    print(f"{OKGREEN}No issues{ENDC}")
    return 0

def build():
    if sys.argv.count("--help") >= 1 or sys.argv.count("-h") >= 1:
        print()
        print(f"{HEADER}usage:{ENDC} build.py build <flags>")
        print()
        print(f"{HEADER}flags:{ENDC}")
        print(f"{OKGREEN} -n --no-fix{ENDC}  doesn't fix import types")
        print(f"{OKGREEN} -h --help{ENDC}    prints help message")
        print()

    elf = OUT / "testbed.elf"
    fixed = OUT / "testbed_fixed.elf"
    rpx = OUT / "testbed.rpx"
    wuhb = OUT / "testbed.wuhb"

    for old in (fixed, rpx, wuhb):
        old.unlink(missing_ok=True)

    try:
        print(f"{HEADER}cargo +nightly build -Zjson-target-spec -p testbed -r{ENDC}")
        subprocess.run(
            ["cargo", "+nightly", "build", "-Zjson-target-spec", "-p", "testbed", "-r"],
            check=True,
            stdout=None,
            stderr=subprocess.PIPE,
            text=True,
        )
    except subprocess.CalledProcessError as e:
        error = e.stderr or ""
        print(e)
        print(error)
        return 1

    if "-n" not in sys.argv and "--no-fix" not in sys.argv:
        data = bytearray(elf.read_bytes())
        shoff = struct.unpack_from(">I", data, 0x20)[0]
        size, count, strndx = struct.unpack_from(">HHH", data, 0x2E)
        names = struct.unpack_from(">I", data, shoff + strndx * size + 16)[0]
     
        found = 0
        for i in range(count):
            header = shoff + i * size
            start = names + struct.unpack_from(">I", data, header)[0]
            name = data[start:data.index(0, start)]
            if name.startswith((b".fimport_", b".dimport_")):
                struct.pack_into(">I", data, header + 4, SHT_RPL_IMPORTS)
                found += 1
     
        if not found:
            sys.exit(f"no import sections found in {elf}")
        fixed.write_bytes(data)
    else:
        fixed = elf

    try:
        print(f"{HEADER}elf2rpl {fixed} {rpx}{ENDC}")
        subprocess.run(
            [TOOLS / "elf2rpl", fixed, rpx],
            check=True,
            stdout=None,
            stderr=subprocess.PIPE,
            text=True,
        )
    except subprocess.CalledProcessError as e:
        error = e.stderr or ""
        print(e)
        print(error)
        return 1

    try:
        print(f"{HEADER}wuhbtool {rpx} {wuhb}{ENDC}")
        subprocess.run(
            [TOOLS / "wuhbtool", rpx, wuhb],
            check=True,
            stdout=None,
            stderr=subprocess.PIPE,
            text=True,
        )
    except subprocess.CalledProcessError as e:
        error = e.stderr or ""
        print(e)
        print(error)
        return 1

    print(f"Build {wuhb} successfuly!")

def main():
    if len(sys.argv) < 2:
        help()
        return 2
    elif sys.argv[1] == "--help" or sys.argv[1] == "-h":
        help()
        return 0
    elif sys.argv[1] == "clippy":
        return clippy()
    elif sys.argv[1] == "check":
        return check()
    elif sys.argv[1] == "build":
        return build()
    else:
        help()
        return 2

if __name__ == "__main__":
    sys.exit(main())