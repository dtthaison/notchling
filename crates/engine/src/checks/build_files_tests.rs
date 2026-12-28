use super::*;
use crate::delegate::test_support::scratch;
use std::path::Path;

fn put(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn names(text: &str) -> Vec<&str> {
    make_targets(text).into_iter().map(|(_, t)| t).collect()
}

fn commands_of(name: &str, files: &[(&str, &str)]) -> Vec<String> {
    let root = scratch(name);
    for (rel, text) in files {
        put(&root, rel, text);
    }
    let found = commands(&root);
    let _ = std::fs::remove_dir_all(&root);
    found
}

#[test]
fn make_targets_are_the_rules_that_are_written() {
    let text = "all: demo\n\ntest:: all\n\t./run\ncheck lint: all # check again\n";
    assert_eq!(
        make_targets(text),
        [(1, "all"), (3, "test"), (5, "check"), (5, "lint")]
    );
}

#[test]
fn what_only_looks_like_a_target_is_not_one() {
    for text in [
        "test := a:b\n",
        "test ::= x\n",
        "test = x\n",
        "DIRS = test: check:\n",
        ".PHONY: test check\n",
        "# test: all\n",
        "\ttest: all\n",
        "test: CFLAGS += -g\n",
        "test: export MODE=fast\n",
        "define usage\ntest: runs the tests\nendef\n",
        "override define usage\ncheck: checks\nendef\n",
        "FILES = a \\\ntest: b\n",
        "$(info test: starting)\n",
        "ifeq ($(GOAL),test:x)\nendif\n",
        "export check: all\n",
    ] {
        let found = names(text);
        assert!(
            !found.contains(&"test") && !found.contains(&"check"),
            "{text:?} gave {found:?}"
        );
    }
}

#[test]
fn a_substitution_reference_is_a_prerequisite_not_a_variable() {
    for text in [
        "test: $(TESTS:.c=.o)\n",
        "test: ${TESTS:.c=.o}\n",
        "test: main.o $(filter-out a=b,$(OBJS)) # all\n",
        "test: $(TESTS:%.c=%.o) ; ./run A=1\n",
    ] {
        assert_eq!(names(text), ["test"], "{text:?}");
    }
    for text in [
        "test: CFLAGS = -g\n",
        "test: CFLAGS += -g\n",
        "test: CFLAGS := $(SRC:.c=.o)\n",
        "test: $(NAME)_FLAGS = -g\n",
        "test: OBJS_$(SRC:.c=.o) = x\n",
    ] {
        assert!(names(text).is_empty(), "{text:?}");
    }
}

#[test]
fn a_makefile_offers_only_the_targets_it_has() {
    assert_eq!(
        commands_of("make-none", &[("Makefile", "all:\n\techo\n")]),
        ["make"]
    );
    assert_eq!(
        commands_of(
            "make-both",
            &[("Makefile", "all:\ncheck: all\ntest: all\n")]
        ),
        ["make", "make test", "make check"]
    );
    assert_eq!(
        commands_of("make-gnu", &[("GNUmakefile", "check:\n")]),
        ["make", "make check"]
    );
}

#[test]
fn reading_a_makefile_never_runs_it() {
    let root = scratch("make-not-run");
    let marker = root.join("ran");
    put(
        &root,
        "Makefile",
        &format!(
            "X := $(shell touch {0})\n$(shell touch {0})\ntest:\n\ttouch {0}\n",
            marker.display()
        ),
    );
    assert_eq!(commands(&root), ["make", "make test"]);
    assert!(!marker.exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn cmake_offers_ctest_only_when_testing_is_on() {
    let plain = [("CMakeLists.txt", "project(a)\n# enable_testing()\n")];
    assert_eq!(
        commands_of("cmake-plain", &plain),
        ["cmake -B build", "cmake --build build"]
    );
    for on in [
        "enable_testing()\n",
        "include(CTest)\n",
        "ENABLE_TESTING ()\n",
    ] {
        assert_eq!(
            commands_of("cmake-tests", &[("CMakeLists.txt", on)]),
            [
                "cmake -B build",
                "cmake --build build",
                "ctest --test-dir build"
            ],
            "{on}"
        );
    }
}

#[test]
fn meson_offers_meson_test_only_when_a_test_is_declared() {
    let plain = [(
        "meson.build",
        "project('a', 'c')\nlatest('x')\n# test('t', e)\n",
    )];
    assert_eq!(
        commands_of("meson-plain", &plain),
        ["meson setup build", "meson compile -C build"]
    );
    let tested = [
        ("meson.build", "project('a', 'c')\nsubdir('tests')\n"),
        ("tests/meson.build", "test('unit', exe)\n"),
    ];
    assert_eq!(
        commands_of("meson-tests", &tested),
        [
            "meson setup build",
            "meson compile -C build",
            "meson test -C build"
        ]
    );
}

#[test]
fn test_declarations_are_found_by_file() {
    assert_eq!(test_declaration("Makefile", "a:\ntest: a\n"), Some(2));
    assert_eq!(
        test_declaration("CMakeLists.txt", "\nadd_test(NAME a COMMAND a)\n"),
        Some(2)
    );
    assert_eq!(
        test_declaration("unit.cmake", "gtest_discover_tests(a)\n"),
        Some(1)
    );
    assert_eq!(
        test_declaration("meson.build", "test ('a', exe)\n"),
        Some(1)
    );
    assert_eq!(test_declaration("meson.build", "x.test('a')\n"), None);
    assert_eq!(test_declaration("main.c", "test: a\n"), None);
}
