#!/usr/bin/env python3
import struct
import capstone
from pathlib import Path

binary_path = Path(__file__).resolve().parent / "gta3"
with open(binary_path, "rb") as f:
    data = f.read()

def vm2off(vm): return vm - 0x1000

cs = capstone.Cs(capstone.CS_ARCH_ARM, capstone.CS_MODE_THUMB)

start = 0x00006b00
end = 0x00006dc0
code = data[vm2off(start):vm2off(end)]

print(f"=== Function Calls in drawFrame (0x{start:08x} - 0x{end:08x}) ===")
for ins in cs.disasm(code, start):
    if ins.mnemonic in ("bl", "blx"):
        print(f"0x{ins.address:08x}:  {ins.mnemonic:<8} {ins.op_str}")

