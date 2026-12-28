#include <assert.h>
#include "list.h"

int main(void) {
    int values[] = {1, 2, 3};
    assert(list_sum(values, 3) == 6);
    return 0;
}
