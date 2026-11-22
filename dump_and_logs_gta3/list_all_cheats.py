#!/usr/bin/env python3
import struct, capstone
from pathlib import Path

binary_path = Path(__file__).resolve().parent / "gta3"
with open(binary_path, "rb") as f: data = f.read()
def vm2off(vm): return vm - 0x1000
cs = capstone.Cs(capstone.CS_ARCH_ARM, capstone.CS_MODE_THUMB)

print("=== Scanning all CCheat functions (0x000C0400 - 0x000C1200) ===")
# Find all function starts (push {..., lr})
funcs = []
for addr in range(0x000C0400, 0x000C1200, 2):
    off = vm2off(addr)
    hw, = struct.unpack('<H', data[off:off+2])
    if (hw & 0xff00) == 0xb500:
        funcs.append(addr)

for i, fn in enumerate(funcs):
    next_fn = funcs[i+1] if i+1 < len(funcs) else fn + 100
    length = next_fn - fn
    code = data[vm2off(fn):vm2off(next_fn)]
    ins_list = list(cs.disasm(code, fn))
    calls = [f"{ins.mnemonic} {ins.op_str}" for ins in ins_list if ins.mnemonic in ("bl", "blx")]
    print(f"Cheat fn at 0x{fn:08X} (len: {length:3d} bytes) calls: {', '.join(calls)}")

