#!/usr/bin/env python3
"""Builds callbacks.bin from callbacks.c and entries.s, next to this file.

Needs clang with the ARM target and ld.lld. The file in the repository is what
the core uses; rebuild it only after a change. Environment: CLANG and LLD.
"""
import os
import pathlib
import subprocess
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
FLAGS = ["-target", "armv4t-none-eabi", "-mcpu=arm7tdmi", "-marm", "-Os", "-ffreestanding",
         "-fno-builtin", "-nostdlib", "-fno-unwind-tables", "-mfloat-abi=soft", "-Wall",
         "-Wextra", "-Wno-parentheses", "-Wno-shift-op-parentheses",
         "-Wno-bitwise-op-parentheses", "-c"]


def main():
    with tempfile.TemporaryDirectory() as folder:
        objects = []
        for source in ("entries.s", "callbacks.c"):
            target = os.path.join(folder, source + ".o")
            subprocess.run([os.environ.get("CLANG", "clang"), "-Qunused-arguments", *FLAGS, HERE / source,
                            "-o", target], check=True)
            objects.append(target)
        subprocess.run([os.environ.get("LLD", "ld.lld"), "-e", "0", "--image-base=0", "-Ttext",
                        "0", "--oformat", "binary", *objects, "-o", HERE / "callbacks.bin"],
                       check=True)


main()
