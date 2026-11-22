#!/usr/bin/env python3
import struct
import capstone
from pathlib import Path

binary_path = Path(__file__).resolve().parent / "gta3"
with open(binary_path, "rb") as f:
    data = f.read()

def vm2off(vm): return vm - 0x1000
def off2vm(off): return off + 0x1000

def get_str(vm):
    if vm < 0x1000 or vm >= len(data) + 0x1000:
        return ""
    off = vm2off(vm)
    end = data.find(b"\x00", off)
    if end == -1 or end - off > 300:
        return ""
    try:
        return data[off:end].decode("latin1")
    except:
        return ""

print("Disassembling __text and tracking PIC addresses...")
cs = capstone.Cs(capstone.CS_ARCH_ARM, capstone.CS_MODE_THUMB)
cs.detail = True

text_start = 0x000023fc
text_end = 0x0019f134
text_data = data[vm2off(text_start):vm2off(text_end)]

regs_low = {}   # reg -> val
regs_high = {}  # reg -> val
regs_val = {}   # reg -> val

# Map of target_vm -> list of (ins_addr, info)
xrefs = {}

# Target strings to search:
targets_to_find = {
    0x001A839A: "Load scripts",
    0x001A8352: "Setup streaming",
    0x001A83A7: "Position dynamic objects",
    0x001A83D0: "Start script",
    0x001A83DC: "Load scene",
    0x001A7D9A: "AMERICAN.GXT",
    0x001A893A: "CCarGenerator::DoInternalProcessing",
    0x001A92FB: "CTheScripts::UpdateObjectIndices",
    0x001A5CE3: "FindGroundZ",
}

for ins in cs.disasm(text_data, text_start):
    addr = ins.address
    m = ins.mnemonic
    op = ins.op_str

    # Reset reg state on branch / call
    if m.startswith('b') or m in ('cbz', 'cbnz', 'bx', 'blx'):
        # Keep tracking within basic blocks, but reset on unconditional jumps
        if m in ('b', 'bx', 'pop'):
            regs_low.clear()
            regs_high.clear()
            regs_val.clear()

    if m == 'movw':
        # movw reg, #imm
        parts = [p.strip() for p in op.split(',')]
        if len(parts) == 2:
            r = parts[0]
            try:
                imm = int(parts[1].replace('#', ''), 0)
                regs_low[r] = imm
                regs_high.pop(r, None)
                regs_val.pop(r, None)
            except:
                pass
    elif m == 'movt':
        parts = [p.strip() for p in op.split(',')]
        if len(parts) == 2:
            r = parts[0]
            try:
                imm = int(parts[1].replace('#', ''), 0)
                regs_high[r] = imm
                if r in regs_low:
                    val = (imm << 16) | regs_low[r]
                    regs_val[r] = val
            except:
                pass
    elif m == 'add' or m == 'adds':
        # add rX, pc
        parts = [p.strip() for p in op.split(',')]
        if len(parts) == 2 and parts[1] == 'pc':
            r = parts[0]
            if r in regs_val:
                offset = regs_val[r]
                # convert signed 32-bit
                if offset >= 0x80000000:
                    offset -= 0x100000000
                pc = addr + 4
                target = (pc + offset) & 0xffffffff
                regs_val[r] = target
                if target in targets_to_find:
                    print(f"XREF to '{targets_to_find[target]}' (0x{target:08X}) at 0x{addr:08X}!")
                    xrefs.setdefault(target, []).append(addr)
        elif len(parts) == 3 and parts[2] == 'pc':
            dst = parts[0]
            src = parts[1]
            if src in regs_val:
                offset = regs_val[src]
                if offset >= 0x80000000:
                    offset -= 0x100000000
                pc = addr + 4
                target = (pc + offset) & 0xffffffff
                regs_val[dst] = target
                if target in targets_to_find:
                    print(f"XREF to '{targets_to_find[target]}' (0x{target:08X}) at 0x{addr:08X}!")
                    xrefs.setdefault(target, []).append(addr)

print("\nXREF Scan complete!")
for t, addrs in xrefs.items():
    print(f"Target 0x{t:08X} ({targets_to_find[t]}): {[hex(a) for a in addrs]}")
