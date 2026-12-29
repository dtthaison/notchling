#include <stdio.h>
#include "list.h"

int main(void) {
    int values[] = {1, 2, 3};
    printf("%d\n", list_sum(values, 3));
    return 0;
}
