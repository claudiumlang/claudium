# Started by QEMU (or another loader with PVH support) in 32-bit mode. Switches
# to 64-bit mode with the first gigabyte mapped to itself, then calls the kernel.
.section .note.Xen, "a", @note
.long 4, 4, 18
.asciz "Xen"
.long start

.section .bss
.align 4096
level4: .skip 4096
level3: .skip 4096
level2: .skip 4096
.skip 65536
stack:

.section .rodata
.align 8
table: .quad 0, 0x00AF9A000000FFFF, 0x00CF92000000FFFF
table_at: .word 23
.long table

.section .text
.code32
.globl start
start:
    cli
    movl $stack, %esp
    movl $level3 + 3, level4
    movl $level2 + 3, level3
    xorl %ecx, %ecx
1:  movl %ecx, %eax
    shll $21, %eax
    orl $0x83, %eax
    movl %eax, level2(, %ecx, 8)
    incl %ecx
    cmpl $512, %ecx
    jne 1b
    movl $level4, %eax
    movl %eax, %cr3
    movl %cr4, %eax
    orl $0x620, %eax            # large addresses, and floating point registers
    movl %eax, %cr4
    movl $0xC0000080, %ecx
    rdmsr
    orl $0x100, %eax
    wrmsr
    movl %cr0, %eax
    andl $~4, %eax
    orl $0x80000003, %eax
    movl %eax, %cr0
    lgdt table_at
    ljmp $8, $long
.code64
long:
    movw $16, %ax
    movw %ax, %ds
    movw %ax, %es
    movw %ax, %ss
    call kernel_main
2:  hlt
    jmp 2b
