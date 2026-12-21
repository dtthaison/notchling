package svc

import "testing"

func TestAdd(t *testing.T) {
	if Add(1, 2) != 3 {
		t.Fatal("bad")
	}
}

func FuzzAdd(f *testing.F) {
	f.Fuzz(func(t *testing.T, a, b int) { Add(a, b) })
}
