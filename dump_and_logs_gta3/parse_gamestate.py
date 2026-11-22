#!/usr/bin/env python3
import struct
import capstone
from pathlib import Path

binary_path = Path(__file__).resolve().parent / "gta3"
with open(binary_path, "rb") as f:
    data = f.read()

def vm2off(vm): return vm - 0x1000

cs = capstone.Cs(capstone.CS_ARCH_ARM, capstone.CS_MODE_THUMB)

# 0x00032274: tbb [pc, r0]
# PC = 0x00032278
tbb_base = 0x00032278
print("=== do_game_state (0x00032268) switch cases ===")
for state in range(13):
    off = vm2off(tbb_base + state)
    tbb_val = data[off]
    target_vm = tbb_base + tbb_val * 2
    print(f"State {state:2d}: target 0x{target_vm:08x}")
    # disassemble 20 bytes of target
    code = data[vm2off(target_vm):vm2off(target_vm+30)]
    ins_list = list(cs.disasm(code, target_vm))
    calls = [f"{i.mnemonic} {i.op_str}" for i in ins_list if i.mnemonic in ("bl", "blx")]
    first_few = [f"{i.mnemonic} {i.op_str}" for i in ins_list[:3]]
    print(f"    first: {'; '.join(first_few)}")
    if calls:
        print(f"    calls: {', '.join(calls)}")

