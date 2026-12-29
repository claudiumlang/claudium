ENTRY(start)
PHDRS { all PT_LOAD FLAGS(7); note PT_NOTE FLAGS(4); }
SECTIONS {
    . = 1M;
    .note : { KEEP(*(.note.Xen)) } :all :note
    .text : { *(.text*) } :all
    .rodata : { *(.rodata* .data.rel.ro*) } :all
    .data : { *(.data*) } :all
    .bss : { *(.bss* COMMON) } :all
    /DISCARD/ : { *(.comment .eh_frame* .note.GNU-stack) }
}
