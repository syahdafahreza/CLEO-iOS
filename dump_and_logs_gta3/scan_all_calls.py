#!/usr/bin/env python3
import struct
from pathlib import Path

binary_path = Path(__file__).resolve().parent / "gta3"
with open(binary_path, "rb") as f:
    data = f.read()

def vm2off(vm): return vm - 0x1000

text_start = 0x000023fc
text_end = 0x0019f134
off_start = vm2off(text_start)
off_end = vm2off(text_end)

calls = {} # target -> list of callers

for off in range(off_start, off_end - 4, 2):
    hw1, = struct.unpack('<H', data[off:off+2])
    if (hw1 & 0xf800) == 0xf000:
        hw2, = struct.unpack('<H', data[off+2:off+4])
        # bl (Thumb-2): hw2 & 0xd000 == 0xd000
        if (hw2 & 0xd000) == 0xd000:
            pc = off + 0x1000
            s = (hw1 >> 10) & 1
            imm10 = hw1 & 0x3ff
            j1 = (hw2 >> 13) & 1
            j2 = (hw2 >> 11) & 1
            imm11 = hw2 & 0x7ff
            i1 = ~(j1 ^ s) & 1
            i2 = ~(j2 ^ s) & 1
            imm25 = (s << 24) | (i1 << 23) | (i2 << 22) | (imm10 << 12) | (imm11 << 1)
            if s:
                imm25 -= (1 << 25)
            target = (pc + 4 + imm25) & 0xffffffff
            calls.setdefault(target, []).append(pc)

print(f"Total unique call targets in binary: {len(calls):,}")

print("\n=== CALLS TO TheScripts AREA (0x00046000 - 0x0004a000) ===")
for target in sorted(calls.keys()):
    if 0x00046000 <= target <= 0x0004a000:
        callers = calls[target]
        print(f"Target 0x{target:08X} called {len(callers)} times by: {[hex(c) for c in callers[:6]]}")

