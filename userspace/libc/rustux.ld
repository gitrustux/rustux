/* Linker script for Rustux programs (static, not position-independent).
   The ELF headers are loaded with the code (at 0x100000) so the library
   can find its own program headers: the thread-local storage template
   (PT_TLS) and dl_iterate_phdr. */

ENTRY(_start)

SECTIONS {
    __image_start = 0x100000;
    . = 0x100000 + SIZEOF_HEADERS;

    /* Code and read-only data */
    .text : {
        *(.text .text.*)
    }
    .rodata : {
        *(.rodata .rodata.*)
        *(.srodata .srodata.*)
        *(.gcc_except_table .gcc_except_table.*)
    }
    /* Unwind tables (C++ exceptions, 2026-12-03, W3): libunwind finds them
       through the program headers (PT_GNU_EH_FRAME, made with
       --eh-frame-hdr) */
    .eh_frame_hdr : {
        *(.eh_frame_hdr)
    }
    .eh_frame : {
        KEEP(*(.eh_frame))
    }
    /* IFUNC relocations (R_X86_64_IRELATIVE: a function chosen for the
       CPU, PHP's string functions for one), applied by the library before
       the constructors (2026-12-03) */
    .rela.dyn : {
        PROVIDE_HIDDEN(__rela_iplt_start = .);
        *(.rela.iplt) *(.rela.dyn .rela.dyn.*)
        PROVIDE_HIDDEN(__rela_iplt_end = .);
    }

    /* Read-write data */
    . = ALIGN(4096);
    /* Thread-local storage template: copied for each thread */
    .tdata : {
        *(.tdata .tdata.*)
    }
    .tbss : {
        *(.tbss .tbss.*)
        *(.tcommon)
    }
    /* Constructors, run by the library before main() */
    .init_array : {
        PROVIDE_HIDDEN(__init_array_start = .);
        KEEP(*(SORT_BY_INIT_PRIORITY(.init_array.*)))
        KEEP(*(.init_array))
        PROVIDE_HIDDEN(__init_array_end = .);
    }
    .fini_array : {
        PROVIDE_HIDDEN(__fini_array_start = .);
        KEEP(*(SORT_BY_INIT_PRIORITY(.fini_array.*)))
        KEEP(*(.fini_array))
        PROVIDE_HIDDEN(__fini_array_end = .);
    }
    .data.rel.ro : {
        *(.data.rel.ro .data.rel.ro.*)
    }
    .got : {
        *(.got) *(.got.plt)
    }
    /* (riscv64's small data, .sdata and .sbss, with the rest: named here,
       so that lld does not place them among the sections above) */
    .data : {
        *(.data .data.*)
        *(.sdata .sdata.*)
    }
    .bss : {
        *(.sbss .sbss.*)
        *(.bss .bss.*)
        *(COMMON)
    }
    __image_end = .;

    /* Notes and compiler comments (the unwind tables are kept above) */
    /DISCARD/ : {
        *(.note*)
        *(.comment)
    }
}
