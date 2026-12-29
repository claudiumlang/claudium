#include "libstats.h"
#include <pthread.h>
#include <string.h>
#include <stdio.h>

// Threads the library did not make itself each get their own state.
static void *work(void *bad) {
    for (int i = 0; i < 2000; i++)
        if (strcmp(greet("abc", i % 3), i % 3 == 0 ? "hello" : i % 3 == 1 ? "hello abc" : "hello abc abc")) *(int *)bad = 1;
    return 0;
}
int main(void) {
    double xs[] = {3, 1};
    Summary s;
    summarize(xs, 2, &s);
    int64_t k[] = {1, 2};
    printf("%g %g %s %d %d\n", s.mean, width(&s), greet("c", 1), kind_of(k, 2) == Kind_Rising, add(2, -5));
    int bad = 0;
    pthread_t t[4];
    for (int i = 0; i < 4; i++) pthread_create(&t[i], 0, work, &bad);
    for (int i = 0; i < 4; i++) pthread_join(t[i], 0);
    printf("bad %d, squares %ld\n", bad, (long)squares(1000));
    fflush(stdout);
    shout("hi");
    boom(9);
}
