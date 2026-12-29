# Made by the test `write_memory` in llvm.rs. Do not edit.
	.att_syntax
	.section	.text.memmove,"ax",@progbits
	.hidden	memmove
	.weak	memmove
	.type	memmove,@function
memmove:
	movq	%rdi, %rax
	cmpq	$128, %rdx
	jbe	.Lmemory0_1
	leaq	-64(%rdx), %rcx
	vmovups	(%rsi), %ymm1
	vmovups	32(%rsi), %ymm2
	vmovups	-64(%rsi,%rdx), %ymm0
	vmovups	-32(%rsi,%rdx), %ymm3
	movq	%rax, %rdi
	subq	%rsi, %rdi
	cmpq	%rdx, %rdi
	jae	.Lmemory0_16
	leal	(%rdx,%rax), %edi
	andl	$31, %edi
	subq	%rdi, %rdx
	.p2align	4
.Lmemory0_24:
	vmovups	-64(%rsi,%rdx), %ymm4
	vmovups	-32(%rsi,%rdx), %ymm5
	vmovaps	%ymm5, -32(%rax,%rdx)
	vmovaps	%ymm4, -64(%rax,%rdx)
	addq	$-64, %rdx
	cmpq	$64, %rdx
	ja	.Lmemory0_24
	jmp	.Lmemory0_25
.Lmemory0_1:
	testq	%rdx, %rdx
	je	.Lmemory0_26
	cmpq	$8, %rdx
	jbe	.Lmemory0_3
	cmpq	$32, %rdx
	jbe	.Lmemory0_7
	cmpq	$64, %rdx
	jbe	.Lmemory0_13
	vmovups	(%rsi), %ymm0
	vmovups	32(%rsi), %ymm1
	vmovups	-64(%rsi,%rdx), %ymm2
	vmovups	-32(%rsi,%rdx), %ymm3
	vmovups	%ymm1, 32(%rax)
	vmovups	%ymm0, (%rax)
	vmovups	%ymm3, -32(%rax,%rdx)
	vmovups	%ymm2, -64(%rax,%rdx)
	vzeroupper
	retq
.Lmemory0_16:
	cmpq	$305419897, %rdx
	setae	%r9b
	movq	%rsi, %rdi
	subq	%rax, %rdi
	cmpq	%rdx, %rdi
	setae	%r10b
	movl	%eax, %r8d
	andl	$31, %r8d
	movl	$32, %edi
	subq	%r8, %rdi
	testb	%r10b, %r9b
	je	.Lmemory0_22
	addq	%r8, %rdx
	addq	$-97, %rdx
	movl	%edx, %r8d
	shrl	$6, %r8d
	incl	%r8d
	andl	$7, %r8d
	je	.Lmemory0_19
	.p2align	4
.Lmemory0_18:
	vmovups	(%rsi,%rdi), %ymm4
	vmovups	32(%rsi,%rdi), %ymm5
	vmovntps	%ymm4, (%rax,%rdi)
	vmovntps	%ymm5, 32(%rax,%rdi)
	addq	$64, %rdi
	decq	%r8
	jne	.Lmemory0_18
.Lmemory0_19:
	cmpq	$448, %rdx
	jb	.Lmemory0_21
	.p2align	4
.Lmemory0_20:
	vmovups	(%rsi,%rdi), %ymm4
	vmovups	32(%rsi,%rdi), %ymm5
	vmovntps	%ymm4, (%rax,%rdi)
	vmovntps	%ymm5, 32(%rax,%rdi)
	vmovups	64(%rsi,%rdi), %ymm4
	vmovups	96(%rsi,%rdi), %ymm5
	vmovntps	%ymm4, 64(%rax,%rdi)
	vmovntps	%ymm5, 96(%rax,%rdi)
	vmovups	128(%rsi,%rdi), %ymm4
	vmovups	160(%rsi,%rdi), %ymm5
	vmovntps	%ymm4, 128(%rax,%rdi)
	vmovntps	%ymm5, 160(%rax,%rdi)
	vmovups	192(%rsi,%rdi), %ymm4
	vmovups	224(%rsi,%rdi), %ymm5
	vmovntps	%ymm4, 192(%rax,%rdi)
	vmovntps	%ymm5, 224(%rax,%rdi)
	vmovups	256(%rsi,%rdi), %ymm4
	vmovups	288(%rsi,%rdi), %ymm5
	vmovntps	%ymm4, 256(%rax,%rdi)
	vmovntps	%ymm5, 288(%rax,%rdi)
	vmovups	320(%rsi,%rdi), %ymm4
	vmovups	352(%rsi,%rdi), %ymm5
	vmovntps	%ymm4, 320(%rax,%rdi)
	vmovntps	%ymm5, 352(%rax,%rdi)
	vmovups	384(%rsi,%rdi), %ymm4
	vmovups	416(%rsi,%rdi), %ymm5
	vmovntps	%ymm4, 384(%rax,%rdi)
	vmovntps	%ymm5, 416(%rax,%rdi)
	vmovups	448(%rsi,%rdi), %ymm4
	vmovups	480(%rsi,%rdi), %ymm5
	vmovntps	%ymm4, 448(%rax,%rdi)
	vmovntps	%ymm5, 480(%rax,%rdi)
	addq	$512, %rdi
	cmpq	%rcx, %rdi
	jb	.Lmemory0_20
.Lmemory0_21:
	sfence
	jmp	.Lmemory0_25
	.p2align	4
.Lmemory0_22:
	vmovups	(%rsi,%rdi), %ymm4
	vmovups	32(%rsi,%rdi), %ymm5
	vmovaps	%ymm5, 32(%rax,%rdi)
	vmovaps	%ymm4, (%rax,%rdi)
	addq	$64, %rdi
	cmpq	%rcx, %rdi
	jb	.Lmemory0_22
.Lmemory0_25:
	vmovups	%ymm1, (%rax)
	vmovups	%ymm2, 32(%rax)
	vmovups	%ymm3, 32(%rax,%rcx)
	vmovups	%ymm0, (%rax,%rcx)
.Lmemory0_26:
	vzeroupper
	retq
.Lmemory0_3:
	cmpq	$3, %rdx
	jbe	.Lmemory0_4
	movl	(%rsi), %ecx
	movl	-4(%rsi,%rdx), %esi
	movl	%ecx, (%rax)
	movl	%esi, -4(%rax,%rdx)
	retq
.Lmemory0_7:
	cmpq	$16, %rdx
	jbe	.Lmemory0_8
	vmovups	(%rsi), %xmm0
	vmovups	-16(%rsi,%rdx), %xmm1
	vmovups	%xmm0, (%rax)
	vmovups	%xmm1, -16(%rax,%rdx)
	retq
.Lmemory0_4:
	cmpq	$1, %rdx
	jne	.Lmemory0_9
	movzbl	(%rsi), %ecx
	movb	%cl, (%rax)
	retq
.Lmemory0_13:
	vmovups	(%rsi), %ymm0
	vmovups	-32(%rsi,%rdx), %ymm1
	vmovups	%ymm0, (%rax)
	vmovups	%ymm1, -32(%rax,%rdx)
	vzeroupper
	retq
.Lmemory0_8:
	movq	(%rsi), %rcx
	movq	-8(%rsi,%rdx), %rsi
	movq	%rcx, (%rax)
	movq	%rsi, -8(%rax,%rdx)
	retq
.Lmemory0_9:
	movzwl	(%rsi), %ecx
	movzwl	-2(%rsi,%rdx), %esi
	movw	%cx, (%rax)
	movw	%si, -2(%rax,%rdx)
	retq
.Lmemory_f_end0:
	.size	memmove, .Lmemory_f_end0-memmove
	.section	.text.memcpy,"ax",@progbits
	.hidden	memcpy
	.weak	memcpy
	.type	memcpy,@function
memcpy:
	jmp	memmove
.Lmemory_f_end1:
	.size	memcpy, .Lmemory_f_end1-memcpy
	.section	.text.memset,"ax",@progbits
	.hidden	memset
	.weak	memset
	.type	memset,@function
memset:
	movq	%rdi, %rax
	vmovd	%esi, %xmm0
	vpbroadcastb	%xmm0, %ymm0
	cmpq	$128, %rdx
	jbe	.Lmemory2_3
	vmovdqu	%ymm0, (%rax)
	vmovdqu	%ymm0, 32(%rax)
	vmovdqu	%ymm0, -32(%rax,%rdx)
	vmovdqu	%ymm0, -64(%rax,%rdx)
	leaq	-64(%rdx), %rcx
	movl	%eax, %esi
	andl	$31, %esi
	movl	$32, %edx
	subq	%rsi, %rdx
	.p2align	4
.Lmemory2_2:
	vmovdqa	%ymm0, (%rax,%rdx)
	vmovdqa	%ymm0, 32(%rax,%rdx)
	addq	$64, %rdx
	cmpq	%rcx, %rdx
	jb	.Lmemory2_2
.Lmemory2_8:
	vzeroupper
	retq
.Lmemory2_3:
	testq	%rdx, %rdx
	je	.Lmemory2_8
	cmpq	$8, %rdx
	jbe	.Lmemory2_9
	cmpq	$32, %rdx
	jbe	.Lmemory2_11
	cmpq	$64, %rdx
	jbe	.Lmemory2_15
	vmovdqu	%ymm0, (%rax)
	vmovdqu	%ymm0, 32(%rax)
	vmovdqu	%ymm0, -32(%rax,%rdx)
	vmovdqu	%ymm0, -64(%rax,%rdx)
	vzeroupper
	retq
.Lmemory2_9:
	vmovd	%xmm0, %ecx
	cmpq	$3, %rdx
	jbe	.Lmemory2_13
	movl	%ecx, (%rax)
	movl	%ecx, -4(%rax,%rdx)
	vzeroupper
	retq
.Lmemory2_11:
	cmpq	$16, %rdx
	jbe	.Lmemory2_16
	vmovdqu	%xmm0, (%rax)
	vmovdqu	%xmm0, -16(%rax,%rdx)
	vzeroupper
	retq
.Lmemory2_13:
	cmpq	$1, %rdx
	jne	.Lmemory2_17
	movb	%sil, (%rax)
	vzeroupper
	retq
.Lmemory2_15:
	vmovdqu	%ymm0, (%rax)
	vmovdqu	%ymm0, -32(%rax,%rdx)
	vzeroupper
	retq
.Lmemory2_16:
	vmovq	%xmm0, %rcx
	movq	%rcx, (%rax)
	movq	%rcx, -8(%rax,%rdx)
	vzeroupper
	retq
.Lmemory2_17:
	movw	%cx, (%rax)
	movw	%cx, -2(%rax,%rdx)
	vzeroupper
	retq
.Lmemory_f_end2:
	.size	memset, .Lmemory_f_end2-memset
	.section	.text.memcmp,"ax",@progbits
	.hidden	memcmp
	.weak	memcmp
	.type	memcmp,@function
memcmp:
	cmpq	$16, %rdx
	jbe	.Lmemory3_1
	vmovdqu	(%rdi), %xmm0
	vpcmpeqb	(%rsi), %xmm0, %xmm0
	vpmovmskb	%xmm0, %r8d
	xorl	$65535, %r8d
	je	.Lmemory3_18
	xorl	%ecx, %ecx
	jmp	.Lmemory3_21
.Lmemory3_1:
	cmpq	$7, %rdx
	jbe	.Lmemory3_2
	movq	(%rdi), %rax
	movq	(%rsi), %rcx
	cmpq	%rcx, %rax
	jne	.Lmemory3_11
	movbeq	-8(%rdi,%rdx), %rax
	movbeq	-8(%rsi,%rdx), %rcx
	jmp	.Lmemory3_15
.Lmemory3_2:
	cmpq	$3, %rdx
	jbe	.Lmemory3_3
	movl	(%rdi), %ecx
	movl	(%rsi), %r8d
	movl	-4(%rdi,%rdx), %eax
	shlq	$32, %rax
	orq	%rcx, %rax
	bswapq	%rax
	movl	-4(%rsi,%rdx), %ecx
	shlq	$32, %rcx
	orq	%r8, %rcx
	jmp	.Lmemory3_14
.Lmemory3_18:
	addq	$-16, %rdx
	xorl	%eax, %eax
	xorl	%ecx, %ecx
	.p2align	4
.Lmemory3_19:
	cmpq	%rdx, %rcx
	je	.Lmemory3_22
	addq	$16, %rcx
	cmpq	%rdx, %rcx
	cmovaeq	%rdx, %rcx
	vmovdqu	(%rdi,%rcx), %xmm0
	vpcmpeqb	(%rsi,%rcx), %xmm0, %xmm0
	vpmovmskb	%xmm0, %r8d
	xorl	$65535, %r8d
	je	.Lmemory3_19
.Lmemory3_21:
	addq	%rcx, %rdi
	addq	%rcx, %rsi
	xorl	%ecx, %ecx
	tzcntl	%r8d, %ecx
	movzbl	(%rcx,%rdi), %eax
	movzbl	(%rcx,%rsi), %ecx
	subl	%ecx, %eax
.Lmemory3_22:
	retq
.Lmemory3_11:
	bswapq	%rax
.Lmemory3_14:
	bswapq	%rcx
.Lmemory3_15:
	cmpq	%rcx, %rax
	seta	%al
	sbbb	$0, %al
	movsbl	%al, %eax
	retq
.Lmemory3_3:
	xorl	%eax, %eax
	testq	%rdx, %rdx
	je	.Lmemory3_22
	movzbl	(%rdi), %ecx
	movzbl	(%rsi), %r8d
	cmpb	%r8b, %cl
	jne	.Lmemory3_9
	cmpq	$1, %rdx
	je	.Lmemory3_22
	movzbl	1(%rdi), %ecx
	movzbl	1(%rsi), %r8d
	cmpb	%r8b, %cl
	jne	.Lmemory3_9
	cmpq	$2, %rdx
	je	.Lmemory3_22
	movzbl	2(%rdi), %ecx
	movzbl	2(%rsi), %r8d
	cmpb	%r8b, %cl
	je	.Lmemory3_22
.Lmemory3_9:
	movzbl	%cl, %eax
	movzbl	%r8b, %ecx
	jmp	.Lmemory3_15
.Lmemory_f_end3:
	.size	memcmp, .Lmemory_f_end3-memcmp
	.section	.text.bcmp,"ax",@progbits
	.hidden	bcmp
	.weak	bcmp
	.type	bcmp,@function
bcmp:
	jmp	memcmp
.Lmemory_f_end4:
	.size	bcmp, .Lmemory_f_end4-bcmp
	.section	.text.strlen,"ax",@progbits
	.hidden	strlen
	.weak	strlen
	.type	strlen,@function
strlen:
	movq	$-1, %rax
	.p2align	4
.Lmemory5_1:
	cmpb	$0, 1(%rdi,%rax)
	leaq	1(%rax), %rax
	jne	.Lmemory5_1
	retq
.Lmemory_f_end5:
	.size	strlen, .Lmemory_f_end5-strlen
	.section	.text.wcslen,"ax",@progbits
	.hidden	wcslen
	.weak	wcslen
	.type	wcslen,@function
wcslen:
	movq	$-1, %rax
	.p2align	4
.Lmemory6_1:
	cmpl	$0, 4(%rdi,%rax,4)
	leaq	1(%rax), %rax
	jne	.Lmemory6_1
	retq
.Lmemory_f_end6:
	.size	wcslen, .Lmemory_f_end6-wcslen
