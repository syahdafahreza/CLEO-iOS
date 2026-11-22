#!/usr/bin/env python3
import struct, capstone
from pathlib import Path

binary_path = Path(__file__).resolve().parent / "gta3"
with open(binary_path, "rb") as f: data = f.read()
def vm2off(vm): return vm - 0x1000
cs = capstone.Cs(capstone.CS_ARCH_ARM, capstone.CS_MODE_THUMB)

# In CGame::Initialise:
# Look at callers of CPlayerInfo::Initialise
# Also look at CWorld::PlayerInFocus
# Let's search for very small functions (10-20 bytes) that load a global pointer, like:
# push {r7, lr}; ldr r0, =Players; ldr r0, [r0]; pop {r7, pc}
# Or bx lr

print("Searching for tiny functions that might be FindPlayerPed...")
text_start = 0x000023fc
text_end = 0x0019f134
off_start = vm2off(text_start)
off_end = vm2off(text_end)

# Let's scan all functions between 0x00030000 and 0x00040000 (CWorld methods)
# CWorld methods are around 0x00033000 - 0x0003b000!
print("Scanning CWorld area (0x00033000 - 0x0003b000)...")
for addr in range(0x00033000, 0x0003b000, 2):
    off = vm2off(addr)
    hw, = struct.unpack('<H', data[off:off+2])
    if hw in (0x4770, 0xbd00, 0xbdf0): # bx lr or pop {pc}
        # Check preceding instructions
        for back in (4, 6, 8, 10, 12, 14, 16):
            p_addr = addr - back
            p_off = vm2off(p_addr)
            p_hw, = struct.unpack('<H', data[p_off:p_off+2])
            if (p_hw & 0xff00) == 0xb500 or (p_hw & 0xff00) == 0xb400 or p_hw == 0xe92d:
                # Valid short function
                code = data[p_off:off+2]
                ins_list = list(cs.disasm(code, p_addr))
                if 2 <= len(ins_list) <= 8:
                    ops = [f"{i.mnemonic} {i.op_str}" for i in ins_list]
                    print(f"Short fn at 0x{p_addr:08x} ({len(ins_list)} ins): {'; '.join(ops)}")
                break

