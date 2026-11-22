#!/usr/bin/env python3
import struct
import capstone
from pathlib import Path

binary_path = Path(__file__).resolve().parent / "gta3"
with open(binary_path, "rb") as f:
    data = f.read()

def vm2off(vm): return vm - 0x1000

cs = capstone.Cs(capstone.CS_ARCH_ARM, capstone.CS_MODE_THUMB)

funcs = [0x00031e74, 0x00032268, 0x00032d28]
for fn in funcs:
    print(f"\n=== Disassembly of 0x{fn:08x} ===")
    code = data[vm2off(fn):vm2off(fn+80)]
    for ins in cs.disasm(code, fn):
        print(f"0x{ins.address:08x}:  {ins.mnemonic:<8} {ins.op_str}")

