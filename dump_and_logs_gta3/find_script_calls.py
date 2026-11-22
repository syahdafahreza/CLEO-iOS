#!/usr/bin/env python3
import struct
import capstone
from pathlib import Path

binary_path = Path(__file__).resolve().parent / "gta3"
with open(binary_path, "rb") as f:
    data = f.read()

def vm2off(vm): return vm - 0x1000

cs = capstone.Cs(capstone.CS_ARCH_ARM, capstone.CS_MODE_THUMB)
cs.detail = True

text_start = 0x000023fc
text_end = 0x0019f134
text_data = data[vm2off(text_start):vm2off(text_end)]

print("Scanning all bl/blx calls to range 0x00046000 - 0x0004a000...")
calls = {}
for ins in cs.disasm(text_data, text_start):
    if ins.mnemonic in ("bl", "blx"):
        for op in ins.operands:
            if op.type == capstone.arm.ARM_OP_IMM:
                target = op.imm
                if 0x00046000 <= target <= 0x0004a000:
                    calls.setdefault(target, []).append(ins.address)

for target in sorted(calls.keys()):
    callers = calls[target]
    print(f"Target 0x{target:08X} called {len(callers)} times: {[hex(c) for c in callers[:5]]}")

