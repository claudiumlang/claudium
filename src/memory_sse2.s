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
	movups	(%rsi), %xmm2
	movups	16(%rsi), %xmm3
	movups	32(%rsi), %xmm4
	movups	48(%rsi), %xmm5
	movups	-64(%rsi,%rdx), %xmm0
	movups	-48(%rsi,%rdx), %xmm1
	movups	-32(%rsi,%rdx), %xmm6
	movups	-16(%rsi,%rdx), %xmm7
	movq	%rax, %rdi
	subq	%rsi, %rdi
	cmpq	%rdx, %rdi
	jae	.Lmemory0_16
	leal	(%rdx,%rax), %edi
	andl	$31, %edi
	subq	%rdi, %rdx
	.p2align	4
.Lmemory0_19:
	movups	-64(%rsi,%rdx), %xmm8
	movups	-48(%rsi,%rdx), %xmm9
	movups	-32(%rsi,%rdx), %xmm10
	movups	-16(%rsi,%rdx), %xmm11
	movaps	%xmm10, -32(%rax,%rdx)
	movaps	%xmm11, -16(%rax,%rdx)
	movaps	%xmm8, -64(%rax,%rdx)
	movaps	%xmm9, -48(%rax,%rdx)
	addq	$-64, %rdx
	cmpq	$64, %rdx
	ja	.Lmemory0_19
	jmp	.Lmemory0_20
.Lmemory0_1:
	testq	%rdx, %rdx
	je	.Lmemory0_21
	cmpq	$8, %rdx
	jbe	.Lmemory0_3
	cmpq	$32, %rdx
	jbe	.Lmemory0_7
	cmpq	$64, %rdx
	jbe	.Lmemory0_13
	movups	(%rsi), %xmm0
	movups	16(%rsi), %xmm1
	movups	32(%rsi), %xmm2
	movups	48(%rsi), %xmm3
	movups	-64(%rsi,%rdx), %xmm4
	movups	-48(%rsi,%rdx), %xmm5
	movups	-32(%rsi,%rdx), %xmm6
	movups	-16(%rsi,%rdx), %xmm7
	movups	%xmm3, 48(%rax)
	movups	%xmm0, (%rax)
	movups	%xmm1, 16(%rax)
	movups	%xmm2, 32(%rax)
	movups	%xmm6, -32(%rax,%rdx)
	movups	%xmm7, -16(%rax,%rdx)
	movups	%xmm4, -64(%rax,%rdx)
	movups	%xmm5, -48(%rax,%rdx)
	retq
.Lmemory0_16:
	movl	%eax, %edi
	andl	$31, %edi
	movl	$32, %edx
	subq	%rdi, %rdx
	.p2align	4
.Lmemory0_17:
	movups	(%rsi,%rdx), %xmm8
	movups	16(%rsi,%rdx), %xmm9
	movups	32(%rsi,%rdx), %xmm10
	movups	48(%rsi,%rdx), %xmm11
	movaps	%xmm10, 32(%rax,%rdx)
	movaps	%xmm11, 48(%rax,%rdx)
	movaps	%xmm8, (%rax,%rdx)
	movaps	%xmm9, 16(%rax,%rdx)
	addq	$64, %rdx
	cmpq	%rcx, %rdx
	jb	.Lmemory0_17
.Lmemory0_20:
	movups	%xmm2, (%rax)
	movups	%xmm3, 16(%rax)
	movups	%xmm4, 32(%rax)
	movups	%xmm5, 48(%rax)
	movups	%xmm6, 32(%rax,%rcx)
	movups	%xmm7, 48(%rax,%rcx)
	movups	%xmm0, (%rax,%rcx)
	movups	%xmm1, 16(%rax,%rcx)
.Lmemory0_21:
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
	movups	(%rsi), %xmm0
	movups	-16(%rsi,%rdx), %xmm1
	movups	%xmm0, (%rax)
	movups	%xmm1, -16(%rax,%rdx)
	retq
.Lmemory0_4:
	cmpq	$1, %rdx
	jne	.Lmemory0_9
	movzbl	(%rsi), %ecx
	movb	%cl, (%rax)
	retq
.Lmemory0_13:
	movups	(%rsi), %xmm0
	movups	16(%rsi), %xmm1
	movups	-32(%rsi,%rdx), %xmm2
	movups	-16(%rsi,%rdx), %xmm3
	movups	%xmm1, 16(%rax)
	movups	%xmm0, (%rax)
	movups	%xmm3, -16(%rax,%rdx)
	movups	%xmm2, -32(%rax,%rdx)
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
	movd	%esi, %xmm0
	punpcklbw	%xmm0, %xmm0
	pshuflw	$0, %xmm0, %xmm1
	pshufd	$68, %xmm1, %xmm0
	cmpq	$128, %rdx
	jbe	.Lmemory2_3
	leaq	-64(%rdx), %rcx
	movdqu	%xmm0, (%rax)
	movdqu	%xmm0, 16(%rax)
	movdqu	%xmm0, 32(%rax)
	movdqu	%xmm0, 48(%rax)
	movdqu	%xmm0, -32(%rax,%rdx)
	movdqu	%xmm0, -16(%rax,%rdx)
	movdqu	%xmm0, -64(%rax,%rdx)
	movdqu	%xmm0, -48(%rax,%rdx)
	movl	%eax, %esi
	andl	$31, %esi
	movl	$32, %edx
	subq	%rsi, %rdx
	.p2align	4
.Lmemory2_2:
	movdqa	%xmm0, (%rax,%rdx)
	movdqa	%xmm0, 16(%rax,%rdx)
	movdqa	%xmm0, 32(%rax,%rdx)
	movdqa	%xmm0, 48(%rax,%rdx)
	addq	$64, %rdx
	cmpq	%rcx, %rdx
	jb	.Lmemory2_2
.Lmemory2_8:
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
	movdqu	%xmm0, (%rax)
	movdqu	%xmm0, 16(%rax)
	movdqu	%xmm0, 32(%rax)
	movdqu	%xmm0, 48(%rax)
	movdqu	%xmm0, -32(%rax,%rdx)
	movdqu	%xmm0, -16(%rax,%rdx)
	movdqu	%xmm0, -64(%rax,%rdx)
	movdqu	%xmm0, -48(%rax,%rdx)
	retq
.Lmemory2_9:
	movd	%xmm1, %ecx
	cmpq	$3, %rdx
	jbe	.Lmemory2_13
	movl	%ecx, (%rax)
	movl	%ecx, -4(%rax,%rdx)
	retq
.Lmemory2_11:
	cmpq	$16, %rdx
	jbe	.Lmemory2_16
	movdqu	%xmm0, (%rax)
	movdqu	%xmm0, -16(%rax,%rdx)
	retq
.Lmemory2_13:
	cmpq	$1, %rdx
	jne	.Lmemory2_17
	movb	%sil, (%rax)
	retq
.Lmemory2_15:
	movdqu	%xmm0, (%rax)
	movdqu	%xmm0, 16(%rax)
	movdqu	%xmm0, -16(%rax,%rdx)
	movdqu	%xmm0, -32(%rax,%rdx)
	retq
.Lmemory2_16:
	movq	%xmm1, %rcx
	movq	%rcx, (%rax)
	movq	%rcx, -8(%rax,%rdx)
	retq
.Lmemory2_17:
	movw	%cx, (%rax)
	movw	%cx, -2(%rax,%rdx)
	retq
.Lmemory_f_end2:
	.size	memset, .Lmemory_f_end2-memset
	.section	.text.memcmp,"ax",@progbits
	.hidden	memcmp
	.weak	memcmp
	.type	memcmp,@function
memcmp:
	cmpq	$16, %rdx
	jbe	.Lmemory3_3
	movdqu	(%rdi), %xmm0
	movdqu	(%rsi), %xmm1
	pcmpeqb	%xmm0, %xmm1
	pmovmskb	%xmm1, %r8d
	xorl	$65535, %r8d
	je	.Lmemory3_8
	xorl	%ecx, %ecx
	jmp	.Lmemory3_11
.Lmemory3_3:
	cmpq	$7, %rdx
	jbe	.Lmemory3_6
	movq	(%rdi), %rax
	movq	(%rsi), %rcx
	cmpq	%rcx, %rax
	jne	.Lmemory3_13
	movq	-8(%rdi,%rdx), %rax
	movq	-8(%rsi,%rdx), %rcx
.Lmemory3_13:
	bswapq	%rax
	jmp	.Lmemory3_14
.Lmemory3_6:
	cmpq	$3, %rdx
	jbe	.Lmemory3_16
	movl	(%rdi), %ecx
	movl	(%rsi), %r8d
	movl	-4(%rdi,%rdx), %eax
	shlq	$32, %rax
	orq	%rcx, %rax
	bswapq	%rax
	movl	-4(%rsi,%rdx), %ecx
	shlq	$32, %rcx
	orq	%r8, %rcx
.Lmemory3_14:
	bswapq	%rcx
.Lmemory3_15:
	cmpq	%rcx, %rax
	seta	%al
	sbbb	$0, %al
	movsbl	%al, %eax
	retq
.Lmemory3_8:
	addq	$-16, %rdx
	xorl	%eax, %eax
	xorl	%ecx, %ecx
	.p2align	4
.Lmemory3_9:
	cmpq	%rdx, %rcx
	je	.Lmemory3_12
	addq	$16, %rcx
	cmpq	%rdx, %rcx
	cmovaeq	%rdx, %rcx
	movdqu	(%rdi,%rcx), %xmm0
	movdqu	(%rsi,%rcx), %xmm1
	pcmpeqb	%xmm0, %xmm1
	pmovmskb	%xmm1, %r8d
	xorl	$65535, %r8d
	je	.Lmemory3_9
.Lmemory3_11:
	addq	%rcx, %rdi
	addq	%rcx, %rsi
	rep		bsfl	%r8d, %ecx
	movzbl	(%rcx,%rdi), %eax
	movzbl	(%rcx,%rsi), %ecx
	subl	%ecx, %eax
.Lmemory3_12:
	retq
.Lmemory3_16:
	xorl	%eax, %eax
	testq	%rdx, %rdx
	je	.Lmemory3_12
	movzbl	(%rdi), %ecx
	movzbl	(%rsi), %r8d
	cmpb	%r8b, %cl
	jne	.Lmemory3_22
	cmpq	$1, %rdx
	je	.Lmemory3_12
	movzbl	1(%rdi), %ecx
	movzbl	1(%rsi), %r8d
	cmpb	%r8b, %cl
	jne	.Lmemory3_22
	cmpq	$2, %rdx
	je	.Lmemory3_12
	movzbl	2(%rdi), %ecx
	movzbl	2(%rsi), %r8d
	cmpb	%r8b, %cl
	je	.Lmemory3_12
.Lmemory3_22:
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
