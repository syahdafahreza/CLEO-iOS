#!/usr/bin/env python3
import struct, capstone
from pathlib import Path

binary_path = Path(__file__).resolve().parent / "gta3"
with open(binary_path, "rb") as f: data = f.read()
def vm2off(vm): return vm - 0x1000
cs = capstone.Cs(capstone.CS_ARCH_ARM, capstone.CS_MODE_THUMB)

print("=== Functions around AMERICAN.GXT (0x00057CD6) ===")
# Find functions around 0x57000 - 0x59000
for addr in range(0x00057800, 0x00058800, 2):
    off = vm2off(addr)
    hw, = struct.unpack('<H', data[off:off+2])
    if (hw & 0xff00) == 0xb500 or hw == 0xe92d:
        code = data[off:off+24]
        ins_list = list(cs.disasm(code, addr))
        if ins_list and ins_list[0].mnemonic.startswith('push'):
            ops = [f"{i.mnemonic} {i.op_str}" for i in ins_list[:3]]
            print(f"Function at 0x{addr:08x}: {', '.join(ops)}")

