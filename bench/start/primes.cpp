#include <cstdint>
#include <cstdio>
int64_t count(int64_t limit) {
    int64_t found = 0;
    for (int64_t n = 2; n < limit; n++) {
        bool prime = true;
        int64_t d = 2;
        while (d * d <= n) {
            if (n % d == 0) { prime = false; break; }
            d++;
        }
        if (prime) found++;
    }
    return found;
}
int main() { printf("%ld\n", count(500000)); }
