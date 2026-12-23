/* Runs short pieces of ARM64 code on this Mac's own chip, for test-arm64-chip.py.
 *
 * The pieces are linked in from CASES, a file of SLOT bytes each. Every piece gets the registers and memory of
 * its record in the input file, at the same addresses as in Surface's interpreter, and saves its own registers
 * in OUT. For each one this writes: the address it ran at, the signal that stopped it or 0, OUT and the memory. */
#include <setjmp.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

#define SLOT 256
#define GUEST 0x100000000000ull   /* STACK in arm_memory.py */
#define SP (GUEST + 0x100000)     /* where the interpreter starts its stack */
#define OUT (SP + 0x1000)
#define SAVED 224
#define NEAR 256                  /* bytes of memory on each side of SP */

struct input { uint64_t x[8]; uint64_t v[16]; uint8_t memory[2 * NEAR]; };

extern const uint8_t cases[], cases_end[];
void enter(const void *code, const struct input *in);

__asm__(".text\n.balign 4096\n.globl _cases, _cases_end, _enter\n"
        "_cases: .incbin \"" CASES "\"\n_cases_end:\n.balign 4\n"
        "_enter:\n"
        "stp x29, x30, [sp, #-160]!\n stp x19, x20, [sp, #16]\n stp x21, x22, [sp, #32]\n"
        "stp x23, x24, [sp, #48]\n stp x25, x26, [sp, #64]\n stp x27, x28, [sp, #80]\n"
        "stp d8, d9, [sp, #96]\n stp d10, d11, [sp, #112]\n stp d12, d13, [sp, #128]\n stp d14, d15, [sp, #144]\n"
        "mov x19, sp\n mov x16, x0\n mov x17, x1\n"
        "ldp q0, q1, [x17, #64]\n ldp q2, q3, [x17, #96]\n ldp q4, q5, [x17, #128]\n ldp q6, q7, [x17, #160]\n"
        "movz x9, #0x1000, lsl #32\n movk x9, #0x10, lsl #16\n mov sp, x9\n"
        "ldp x0, x1, [x17]\n ldp x2, x3, [x17, #16]\n ldp x4, x5, [x17, #32]\n ldp x6, x7, [x17, #48]\n"
        "mov x8, #0\n mov x9, #0\n mov x10, #0\n mov x11, #0\n mov x12, #0\n mov x13, #0\n mov x14, #0\n mov x15, #0\n"
        "blr x16\n"
        "mov sp, x19\n"
        "ldp x19, x20, [sp, #16]\n ldp x21, x22, [sp, #32]\n ldp x23, x24, [sp, #48]\n ldp x25, x26, [sp, #64]\n"
        "ldp x27, x28, [sp, #80]\n ldp d8, d9, [sp, #96]\n ldp d10, d11, [sp, #112]\n ldp d12, d13, [sp, #128]\n"
        "ldp d14, d15, [sp, #144]\n ldp x29, x30, [sp], #160\n ret\n");

static sigjmp_buf back;
static void stopped(int number) { siglongjmp(back, number); }

int main(int argc, char **argv) {
    static char other[65536];   /* The code may have moved the stack pointer anywhere. */
    stack_t stack = {.ss_sp = other, .ss_size = sizeof other};
    struct sigaction action = {.sa_handler = stopped, .sa_flags = SA_ONSTACK};
    FILE *in = argc == 3 ? fopen(argv[1], "rb") : NULL, *out = in ? fopen(argv[2], "wb") : NULL;
    if (!out) return fputs("usage: arm64-chip INPUT OUTPUT\n", stderr), 2;
    if (mmap((void *)GUEST, 0x200000, PROT_READ | PROT_WRITE, MAP_ANON | MAP_PRIVATE, -1, 0) != (void *)GUEST)
        return fputs("the guest's addresses are taken\n", stderr), 2;
    sigaltstack(&stack, NULL);
    for (int *s = (int[]){SIGILL, SIGSEGV, SIGBUS, SIGFPE, SIGTRAP, 0}; *s; s++) sigaction(*s, &action, NULL);
    alarm(120);
    static struct input record;
    for (const uint8_t *code = cases; code < cases_end; code += SLOT) {
        if (fread(&record, sizeof record, 1, in) != 1) return fputs("too little input\n", stderr), 2;
        memset((void *)(SP - 4096), 0, 8192);   /* What a case before this one left further away. */
        memcpy((void *)(SP - NEAR), record.memory, sizeof record.memory);
        memset((void *)OUT, 0, SAVED);
        uint64_t head[2] = {(uint64_t)code, 0};
        int number = sigsetjmp(back, 1);
        if (!number) enter(code, &record);
        head[1] = number;
        fwrite(head, sizeof head, 1, out);
        fwrite((void *)OUT, SAVED, 1, out);
        fwrite((void *)(SP - NEAR), 2 * NEAR, 1, out);
    }
    return fclose(out) ? 2 : 0;
}
