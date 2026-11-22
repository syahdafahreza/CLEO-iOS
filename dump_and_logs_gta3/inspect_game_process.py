#!/usr/bin/env python3
import struct
import capstone
from pathlib import Path

binary_path = Path(__file__).resolve().parent / "gta3"
with open(binary_path, "rb") as f:
    data = f.read()

def vm2off(vm): return vm - 0x1000

cs = capstone.Cs(capstone.CS_ARCH_ARM, capstone.CS_MODE_THUMB)

start = 0x00024190
# Read 1200 bytes of CGame::Process
code = data[vm2off(start):vm2off(start+1500)]

print("=== Disassembly of CGame::Process (0x00024190) ===")
for ins in cs.disasm(code, start):
    if ins.mnemonic in ("bl", "blx"):
        print(f"0x{ins.address:08x}:  {ins.mnemonic:<8} {ins.op_str}")
    # Stop at pop {..., pc}
    if "pc" in ins.op_str and ins.mnemonic.startswith("pop"):
        print(f"0x{ins.address:08x}:  {ins.mnemonic:<8} {ins.op_str}  <-- END OF FUNCTION")
        break

