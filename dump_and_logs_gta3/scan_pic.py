#!/usr/bin/env python3
import struct
from pathlib import Path

binary_path = Path(__file__).resolve().parent / "gta3"
with open(binary_path, "rb") as f:
    data = f.read()

def vm2off(vm): return vm - 0x1000

def decode_movw(hw1, hw2):
    if (hw1 & 0xfbf0) != 0xf240: return None, None
    i = (hw1 >> 10) & 1
    imm4 = hw1 & 0xf
    imm3 = (hw2 >> 12) & 0x7
    rd = (hw2 >> 8) & 0xf
    imm8 = hw2 & 0xff
    return rd, (imm4 << 12) | (i << 11) | (imm3 << 8) | imm8

def decode_movt(hw1, hw2):
    if (hw1 & 0xfbf0) != 0xf2c0: return None, None
    i = (hw1 >> 10) & 1
    imm4 = hw1 & 0xf
    imm3 = (hw2 >> 12) & 0x7
    rd = (hw2 >> 8) & 0xf
    imm8 = hw2 & 0xff
    return rd, (imm4 << 12) | (i << 11) | (imm3 << 8) | imm8

text_start = 0x000023fc
text_end = 0x0019f134
off_start = vm2off(text_start)
off_end = vm2off(text_end)

reg_imm = [None] * 16
matches = []

# Targets we specifically care about
targets_of_interest = [
    "scripts", "thescripts", "american.gxt", "load scripts", "setup streaming",
    "cgame", "initialise", "findplayerped", "findgroundz", "cheat", "splash",
    "touch", "audio", "police", "wanted", "weapon", "vehicle"
]

results = []

for off in range(off_start, off_end, 2):
    vm = off + 0x1000
    hw1, = struct.unpack('<H', data[off:off+2])

    # Reset on unconditional jump/return (bx lr, b.w, etc.)
    if hw1 in (0x4770, 0xbd00, 0xbdf0): # bx lr, pop {pc}
        reg_imm = [None] * 16

    # 32-bit Thumb instruction check
    if (hw1 & 0xe000) == 0xe000 and (hw1 & 0x1800) != 0:
        if off + 4 <= off_end:
            hw2, = struct.unpack('<H', data[off+2:off+4])
            rd, imm = decode_movw(hw1, hw2)
            if rd is not None:
                reg_imm[rd] = imm
            rd, imm = decode_movt(hw1, hw2)
            if rd is not None and reg_imm[rd] is not None:
                reg_imm[rd] = (imm << 16) | (reg_imm[rd] & 0xffff)

    # Check add rd, pc: 0x4478..0x447f (add r0..r7, pc) or add.w
    if (hw1 & 0xff78) == 0x4478:
        rd = hw1 & 0x7
        if reg_imm[rd] is not None:
            offset = reg_imm[rd]
            pc = vm + 4
            target = (pc + offset) & 0xffffffff
            # Read string if in cstring: 0x001a3920 - 0x001b237f
            if 0x001a3920 <= target <= 0x001b237f:
                s_off = vm2off(target)
                s_end = data.find(b'\x00', s_off)
                if s_end != -1 and s_end - s_off < 200:
                    s = data[s_off:s_end].decode('latin1', errors='replace')
                    results.append((vm, rd, target, s))
                    reg_imm[rd] = None

print(f"Total string references discovered: {len(results):,}")
print("\n--- KEY REFERENCES FOUND ---")
for vm, rd, target, s in results:
    s_lower = s.lower()
    if any(k in s_lower for k in targets_of_interest):
        print(f"0x{vm:08X} (r{rd}) -> 0x{target:08X}: \"{s}\"")
