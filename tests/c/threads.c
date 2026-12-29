// Calls back from threads that Claudium knows nothing about.
#include <pthread.h>
typedef long (*F)(long);
typedef struct { F f; long i, r; } Job;
static void *run(void *p) {
    Job *j = p;
    for (int k = 0; k < 200; k++) j->r += j->f(j->i);
    return 0;
}
long many(F f, long rounds) {
    long sum = 0;
    for (long r = 0; r < rounds; r++) {
        pthread_t t[8];
        Job j[8];
        for (int i = 0; i < 8; i++) {
            j[i] = (Job){ f, i, 0 };
            pthread_create(t + i, 0, run, j + i);
        }
        for (int i = 0; i < 8; i++) {
            pthread_join(t[i], 0);
            sum += j[i].r;
        }
    }
    return sum;
}
