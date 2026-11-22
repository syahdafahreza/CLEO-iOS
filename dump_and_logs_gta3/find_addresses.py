#!/usr/bin/env python3
import struct
import re
from pathlib import Path
import capstone

binary_path = Path(__file__).resolve().parent / "gta3"
with open(binary_path, "rb") as f:
    data = f.read()

def vm2off(vm):
    return vm - 0x1000

def off2vm(off):
    return off + 0x1000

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

print("=== 1. SEARCHING C++ METHOD STRINGS IN __cstring ===")
start = vm2off(0x001a3920)
end = vm2off(0x001b237f)
cstring_data = data[start:end]

cpp_methods = []
for m in re.finditer(rb'([A-Za-z0-9_]+::[A-Za-z0-9_]+[^\x00]*)', cstring_data):
    vm = 0x001a3920 + m.start()
    s = m.group(1).decode("latin1", errors="replace")
    cpp_methods.append((vm, s))
    print(f"  0x{vm:08X}: {s}")

print(f"\nTotal C++ method strings: {len(cpp_methods)}")

print("\n=== 2. SEARCHING SPECIFIC GTA STRINGS ===")
search_terms = [
    b"CTheScripts",
    b"Load scripts",
    b"Setup streaming",
    b"AMERICAN.GXT",
    b"splash",
    b"FindGroundZ",
    b"ProcessControl",
    b"ProcessCollision",
    b"SetWantedLevel",
    b"GiveWeapon",
    b"cheat",
    b"CHEAT",
    b"BANGBANG",
    b"GUNS",
    b"GESUND",
    b"TURTOISE",
    b"TORTOISE",
    b"IFIWERE",
    b"NOPOLICE",
    b"MOREPOLICE",
    b"CGame",
    b"Initialise",
    b"CRunningScript",
    b"ScriptsArray",
]

found_strings = {}
for term in search_terms:
    matches = [m.start() for m in re.finditer(re.escape(term), data, re.IGNORECASE)]
    if matches:
        vms = [off2vm(m) for m in matches]
        found_strings[term.decode("latin1")] = vms
        vms_str = ", ".join(f"0x{v:08X}" for v in vms[:5])
        print(f"  [MATCH] '{term.decode('latin1')}': {len(matches)} found at {vms_str}")
    else:
        print(f"  [ - ] '{term.decode('latin1')}': not found")

