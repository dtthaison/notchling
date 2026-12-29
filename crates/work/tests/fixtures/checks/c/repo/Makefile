CC ?= cc
CFLAGS += -std=c11 -Wall -Wextra -Iinclude

all: demo

demo: src/main.c src/list.c
	$(CC) $(CFLAGS) -o $@ $^

test: tests/test_list
	./tests/test_list

tests/test_list: tests/test_list.c src/list.c
	$(CC) $(CFLAGS) -o $@ $^

.PHONY: all test
