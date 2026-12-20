#!/usr/bin/env python3
"""elf2efi.py ELF EFI: make a UEFI application (PE32+) of a static-PIE ELF.

For riscv64, which Rust has no UEFI target for and LLVM cannot write
COFF for: rboot and the kernel are linked as static-PIE ELF with
targets/riscv64gc-unknown-uefi-elf.json (at 0x1000, so the first page is
free for the PE headers; relocations applied in place by
`--apply-dynamic-relocs`), and this makes the PE file the firmware
loads, as EDK2's GenFw and systemd's elf2efi do:

- one PE section per PT_LOAD segment (R: .rdata, RX: .text, RW: .data),
  starting at the page of its first section the program needs (the
  dynamic symbols, hash tables and relocations below it are left out;
  the bytes from the page's start to there are zero);
- a .reloc section: an IMAGE_REL_BASED_DIR64 for each R_RISCV_RELATIVE,
  whose addend the linker has already written in place; any other
  relocation type is an error;
- image base 0, so an RVA is the ELF's address and the relocated values
  (link-time addresses) move by the load address; section alignment
  4096, subsystem 10 (EFI application), the ELF's entry point; no time
  stamp, so the same ELF makes the same file.

Only riscv64 for now (machine 0x5064); x86-64 and aarch64 are linked as
PE by rustc itself.
"""
import struct
import sys

PAGE = 0x1000
FILE_ALIGN = 0x200

EM_RISCV = 243
PT_LOAD = 1
PF_X, PF_W = 1, 2
SHF_ALLOC = 2
SHT_RELA, SHT_DYNAMIC, SHT_DYNSYM, SHT_HASH, SHT_STRTAB = 4, 6, 11, 5, 3
SHT_GNU_HASH = 0x6FFFFFF6
R_RISCV_NONE, R_RISCV_RELATIVE = 0, 3

IMAGE_FILE_MACHINE_RISCV64 = 0x5064
IMAGE_REL_BASED_ABSOLUTE, IMAGE_REL_BASED_DIR64 = 0, 10

# sections a loaded program does not need: what the ELF dynamic loader
# would read, which the PE loader replaces with .reloc
NOT_LOADED = {SHT_RELA, SHT_DYNAMIC, SHT_DYNSYM, SHT_HASH, SHT_GNU_HASH, SHT_STRTAB}


def up(x, a):
    return (x + a - 1) // a * a


def die(msg):
    sys.exit('elf2efi: ' + msg)


def main():
    if len(sys.argv) != 3:
        die('usage: elf2efi.py ELF EFI')
    elf = open(sys.argv[1], 'rb').read()
    if elf[:4] != b'\x7fELF' or elf[4] != 2 or elf[5] != 1:
        die('not a 64-bit little-endian ELF file')
    (e_type, e_machine, _, e_entry, e_phoff, e_shoff, _, _, e_phentsize, e_phnum,
     e_shentsize, e_shnum, _) = struct.unpack_from('<HHIQQQIHHHHHH', elf, 16)
    if e_machine != EM_RISCV:
        die('machine %d: only riscv64 (243)' % e_machine)
    if e_type != 3:
        die('not a position-independent executable (link as static-pie)')

    phdrs = [struct.unpack_from('<IIQQQQQQ', elf, e_phoff + i * e_phentsize) for i in range(e_phnum)]
    shdrs = [struct.unpack_from('<IIQQQQIIQQ', elf, e_shoff + i * e_shentsize) for i in range(e_shnum)]
    for p in phdrs:
        if p[0] == 3:  # PT_INTERP
            die('has an interpreter (link with --no-dynamic-linker)')

    # the relocations: every SHT_RELA section that is loaded (.rela.dyn)
    relocs = []
    for (name, typ, flags, addr, off, size, link, info, align, entsize) in shdrs:
        if typ == 9 and flags & SHF_ALLOC:
            die('REL relocations; only RELA is handled')
        if typ == 19 and flags & SHF_ALLOC:
            die('RELR relocations: link with --pack-dyn-relocs=none')
        if typ == SHT_RELA and flags & SHF_ALLOC:
            for i in range(size // 24):
                r_off, r_info, r_add = struct.unpack_from('<QQq', elf, off + i * 24)
                t = r_info & 0xFFFFFFFF
                if t == R_RISCV_NONE:
                    continue
                if t != R_RISCV_RELATIVE:
                    die('relocation type %d at %#x: only R_RISCV_RELATIVE (static-pie)' % (t, r_off))
                relocs.append((r_off, r_add))

    # one PE section per loaded segment, from its first needed section's page
    loaded = [p for p in phdrs if p[0] == PT_LOAD and p[5] > 0]
    loaded.sort(key=lambda p: p[3])
    sections = []  # (name, rva, vsize, data, characteristics)
    for (_, pflags, poff, pvaddr, _, pfilesz, pmemsz, _) in loaded:
        seg_end = pvaddr + pmemsz
        need = [s for s in shdrs
                if s[2] & SHF_ALLOC and s[1] not in NOT_LOADED and s[5] > 0
                and pvaddr <= s[3] < seg_end]
        if not need:
            continue
        first = min(s[3] for s in need)
        start = first // PAGE * PAGE
        lo = max(first, pvaddr)
        file_end = pvaddr + pfilesz
        data = bytes(lo - start) + elf[poff + (lo - pvaddr):poff + (file_end - pvaddr)] if file_end > lo else b''
        if pflags & PF_X:
            name, ch = b'.text', 0x60000020      # code, execute, read
        elif pflags & PF_W:
            name, ch = b'.data', 0xC0000040      # initialized data, read, write
        else:
            name, ch = b'.rdata', 0x40000040     # initialized data, read
        if pflags & PF_X and pflags & PF_W:
            die('a segment both writable and executable')
        sections.append([name, start, seg_end - start, data, ch])

    if not sections:
        die('nothing to load')
    for a, b in zip(sections, sections[1:]):
        if a[1] + a[2] > b[1]:
            die('segments share a page (%#x, %#x): link with -z separate-loadable-segments' % (a[1], b[1]))

    # .reloc: DIR64 per page, entries sorted
    def in_section(rva):
        return any(s[1] <= rva and rva + 8 <= s[1] + len(s[3]) for s in sections)
    pages = {}
    for r_off, r_add in relocs:
        if not in_section(r_off):
            die('relocation at %#x outside the loaded data' % r_off)
        got = struct.unpack_from('<q', elf, file_offset(phdrs, r_off))[0]
        if got != r_add:
            die('relocation at %#x not applied in place (link with --apply-dynamic-relocs)' % r_off)
        pages.setdefault(r_off // PAGE * PAGE, []).append(r_off % PAGE)
    reloc = bytearray()
    for page in sorted(pages):
        ents = [(IMAGE_REL_BASED_DIR64 << 12) | o for o in sorted(pages[page])]
        if len(ents) % 2:
            ents.append(IMAGE_REL_BASED_ABSOLUTE << 12)
        reloc += struct.pack('<II', page, 8 + 2 * len(ents)) + struct.pack('<%dH' % len(ents), *ents)
    last = sections[-1]
    reloc_rva = up(last[1] + last[2], PAGE)
    if reloc:
        sections.append([b'.reloc', reloc_rva, len(reloc), bytes(reloc), 0x42000040])  # discardable

    if not any(s[1] <= e_entry < s[1] + s[2] and s[4] & 0x20000000 for s in sections):
        die('the entry point %#x is not in code' % e_entry)

    # headers: DOS stub, PE signature, COFF header, PE32+ optional header, section table
    nsec = len(sections)
    hdr_size = up(0x40 + 4 + 20 + 240 + 40 * nsec, FILE_ALIGN)
    if hdr_size > sections[0][1]:
        die('the first section (%#x) is inside the headers (%#x bytes)' % (sections[0][1], hdr_size))
    image_size = up(sections[-1][1] + sections[-1][2], PAGE)

    out = bytearray(hdr_size)
    raw = []
    pos = hdr_size
    for s in sections:
        n = up(len(s[3]), FILE_ALIGN)
        raw.append((pos if n else 0, n))
        pos += n

    code = sum(s[2] for s in sections if s[4] & 0x20)
    idata = sum(s[2] for s in sections if s[4] & 0x40)
    base_of_code = min((s[1] for s in sections if s[4] & 0x20), default=0)

    struct.pack_into('<2s58xI', out, 0, b'MZ', 0x40)
    struct.pack_into('<4s', out, 0x40, b'PE\0\0')
    # machine, sections, time stamp, symbols, symbol count, optional header size,
    # characteristics: executable, line numbers stripped, large addresses, debug stripped
    struct.pack_into('<HHIIIHH', out, 0x44, IMAGE_FILE_MACHINE_RISCV64, nsec, 0, 0, 0, 240, 0x0226)
    opt = 0x58
    struct.pack_into('<HBBIIIII', out, opt, 0x20B, 14, 0, code, idata, 0, e_entry, base_of_code)
    struct.pack_into('<QIIHHHHHHIIIIHHQQQQII', out, opt + 24,
                     0,                  # image base: RVA = ELF address
                     PAGE, FILE_ALIGN,
                     0, 0, 0, 0, 0, 0,   # OS, image, subsystem versions
                     0,                  # Win32VersionValue
                     image_size, hdr_size,
                     0,                  # checksum
                     10,                 # EFI application
                     0x0140,             # dynamic base, NX compatible
                     0x100000, 0x1000, 0x100000, 0x1000,
                     0, 16)
    dirs = opt + 112
    if reloc:
        struct.pack_into('<II', out, dirs + 5 * 8, reloc_rva, len(reloc))
    sec = opt + 240
    for i, (name, rva, vsize, data, ch) in enumerate(sections):
        struct.pack_into('<8sIIIIIIHHI', out, sec + 40 * i, name, vsize, rva,
                         raw[i][1], raw[i][0], 0, 0, 0, 0, ch)
    for i, s in enumerate(sections):
        if raw[i][1]:
            out += s[3] + bytes(raw[i][1] - len(s[3]))
    with open(sys.argv[2], 'wb') as f:
        f.write(out)


def file_offset(phdrs, vaddr):
    for p in phdrs:
        if p[0] == PT_LOAD and p[3] <= vaddr and vaddr + 8 <= p[3] + p[5]:
            return p[2] + (vaddr - p[3])
    die('address %#x is not in the file' % vaddr)


if __name__ == '__main__':
    main()
