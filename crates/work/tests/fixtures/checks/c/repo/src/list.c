#include <assert.h>
#include "list.h"

int list_sum(const int *values, int count) {
    int sum = 0;
    assert(count >= 0);
    for (int i = 0; i < count; i++) {
        sum += values[i];
    }
    return sum;
}
