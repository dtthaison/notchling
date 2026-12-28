use super::files::{DiskFiles, MemFiles};
use super::model::{FileKind, ItemState, Scorecard};
use super::upgrades::fitting;
use super::*;

const MAKE: &str = "all: demo\n";
const MAIN_C: &str = "int main(void) { return 0; }\n";

fn card(files: &[(&str, &str)]) -> Scorecard {
    scan("demo", &MemFiles::new(files), &NoSpawn)
}

fn stacks(card: &Scorecard) -> Vec<&'static str> {
    card.stacks.iter().map(|s| s.id()).collect()
}

fn packages(card: &Scorecard) -> Vec<(&str, &'static str)> {
    card.packages
        .iter()
        .map(|p| (p.path.as_str(), p.stack.id()))
        .collect()
}

fn state(card: &Scorecard, id: &str) -> Option<ItemState> {
    card.layers
        .iter()
        .flat_map(|l| l.items.iter())
        .find(|i| i.item == id)
        .map(|i| i.state)
}

fn c_jobs(card: &Scorecard) -> Vec<&'static str> {
    fitting(card)
        .into_iter()
        .filter(|j| j.stack == "c")
        .map(|j| j.id.as_str())
        .collect()
}

fn package_state(card: &Scorecard, path: &str, id: &str) -> Option<ItemState> {
    card.packages
        .iter()
        .filter(|p| p.path == path)
        .flat_map(|p| p.items.iter())
        .find(|i| i.item == id)
        .map(|i| i.state)
}

fn kinds(card: &Scorecard) -> Vec<(&str, u32)> {
    card.seen
        .iter()
        .map(|FileKind { kind, files }| (kind.as_str(), *files))
        .collect()
}

#[test]
fn a_c_project_with_a_makefile_has_a_stack() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/checks/c/repo");
    let found = scan("c", &DiskFiles::new(&root), &NoSpawn);
    assert_eq!(stacks(&found), ["c"]);
    assert_eq!(state(&found, "lint"), Some(ItemState::Present));
    assert_eq!(state(&found, "types"), Some(ItemState::Present));
    assert_eq!(state(&found, "unit"), Some(ItemState::Present));
    assert_eq!(state(&found, "format"), Some(ItemState::Missing));
    assert_eq!(state(&found, "sanitizers"), Some(ItemState::Missing));
    assert!(found.seen.is_empty());
    assert_eq!(c_jobs(&found), ["c.clang-format", "c.sanitizers"]);
}

#[test]
fn cmake_and_meson_projects_are_c_projects() {
    let cmake = card(&[
        (
            "CMakeLists.txt",
            "enable_testing()\nadd_test(NAME a COMMAND a)\n",
        ),
        ("src/a.cpp", MAIN_C),
        ("src/CMakeLists.txt", "add_library(a a.cpp)\n"),
        ("include/a.hpp", "#pragma once\n"),
    ]);
    assert_eq!(packages(&cmake), [(".", "c")]);
    assert_eq!(state(&cmake, "unit"), Some(ItemState::Present));
    assert_eq!(state(&cmake, "build-entry"), Some(ItemState::Present));

    let meson = card(&[
        ("meson.build", "project('a', 'c')\ntest('a', exe)\n"),
        ("a.c", MAIN_C),
    ]);
    assert_eq!(packages(&meson), [(".", "c")]);
    assert_eq!(state(&meson, "unit"), Some(ItemState::Present));
    assert_eq!(state(&meson, "lint"), Some(ItemState::Missing));
}

#[test]
fn a_cpp_project_without_tools_is_offered_all_three_jobs() {
    let found = card(&[("Makefile", MAKE), ("a.cc", MAIN_C), ("a.h", "")]);
    assert_eq!(stacks(&found), ["c"]);
    assert_eq!(state(&found, "unit"), Some(ItemState::Missing));
    assert_eq!(
        c_jobs(&found),
        ["c.warnings", "c.clang-format", "c.sanitizers"]
    );
}

#[test]
fn what_a_job_asks_for_fills_its_item() {
    let found = card(&[
        (
            "Makefile",
            "CFLAGS = -Wall -Wextra\nasan: CFLAGS += -fsanitize=address,undefined\nasan: test\ntest:\n",
        ),
        (".clang-format", "BasedOnStyle: LLVM\n"),
        ("a.c", MAIN_C),
    ]);
    assert_eq!(state(&found, "lint"), Some(ItemState::Present));
    assert_eq!(state(&found, "format"), Some(ItemState::Present));
    assert_eq!(state(&found, "sanitizers"), Some(ItemState::Present));
    assert!(c_jobs(&found).is_empty());
}

#[test]
fn wall_alone_or_a_commented_flag_is_not_the_whole_lint() {
    let some = card(&[("Makefile", "CFLAGS = -Wall\n"), ("a.c", MAIN_C)]);
    assert_eq!(state(&some, "lint"), Some(ItemState::Partial));
    let none = card(&[
        ("Makefile", "CFLAGS = -O2 # -Wall -Wextra\n"),
        ("a.c", MAIN_C),
    ]);
    assert_eq!(state(&none, "lint"), Some(ItemState::Missing));
}

#[test]
fn a_makefile_in_a_project_of_another_stack_does_not_make_it_c() {
    let manifests = [
        ("go.mod", "module a\n", "go", "a.go"),
        (
            "Cargo.toml",
            "[package]\nname = \"a\"\n",
            "rust",
            "src/lib.rs",
        ),
        ("package.json", "{}", "typescript", "a.ts"),
        ("pyproject.toml", "", "python", "a.py"),
    ];
    for (manifest, text, stack, source) in manifests {
        let plain = card(&[("Makefile", MAKE), (manifest, text), (source, "")]);
        assert_eq!(stacks(&plain), [stack]);
        let shim = card(&[
            ("Makefile", MAKE),
            (manifest, text),
            (source, ""),
            ("shim.c", MAIN_C),
        ]);
        assert_eq!(stacks(&shim), [stack], "a shim beside {manifest}");
    }
}

#[test]
fn c_code_with_its_own_build_file_inside_another_stack_is_a_c_package() {
    let found = card(&[
        ("go.mod", "module a\n"),
        ("Makefile", MAKE),
        ("a.go", ""),
        ("b.go", ""),
        ("native/Makefile", MAKE),
        ("native/a.c", MAIN_C),
    ]);
    assert_eq!(packages(&found), [(".", "go"), ("native", "c")]);
}

#[test]
fn a_c_project_keeps_its_stack_beside_a_few_scripts() {
    let found = card(&[
        ("Makefile", MAKE),
        ("src/Makefile", MAKE),
        ("src/a.c", MAIN_C),
        ("src/b.c", ""),
        ("src/c.c", ""),
        ("src/a.h", ""),
        ("setup.py", ""),
        ("tools/gen.py", ""),
        ("deps/lua/Makefile", MAKE),
        ("deps/lua/lua.c", MAIN_C),
    ]);
    assert_eq!(packages(&found), [(".", "python"), (".", "c")]);
}

#[test]
fn an_apps_platform_runners_and_vendored_code_are_not_c_packages() {
    let flutter = card(&[
        ("pubspec.yaml", "name: a\n"),
        ("lib/main.dart", ""),
        ("linux/CMakeLists.txt", "add_executable(a runner/main.cc)\n"),
        ("linux/runner/main.cc", MAIN_C),
        ("windows/CMakeLists.txt", ""),
        ("windows/runner/main.cpp", MAIN_C),
    ]);
    assert_eq!(stacks(&flutter), ["dart"]);
    let vendored = card(&[
        ("third_party/z/Makefile", MAKE),
        ("third_party/z/z.c", MAIN_C),
    ]);
    assert!(stacks(&vendored).is_empty());
}

#[test]
fn a_build_file_or_sources_alone_are_not_a_c_project() {
    assert!(stacks(&card(&[("Makefile", MAKE), ("doc.md", "")])).is_empty());
    assert!(stacks(&card(&[("a.c", MAIN_C)])).is_empty());
}

#[test]
fn a_lockfile_is_asked_only_of_a_project_with_c_packages_to_lock() {
    let plain = card(&[("Makefile", MAKE), ("a.c", MAIN_C)]);
    assert_eq!(state(&plain, "lockfile"), Some(ItemState::NotApplicable));
    let conan = card(&[
        ("CMakeLists.txt", ""),
        ("conanfile.txt", ""),
        ("a.c", MAIN_C),
    ]);
    assert_eq!(state(&conan, "lockfile"), Some(ItemState::Missing));
    let locked = card(&[
        ("CMakeLists.txt", ""),
        ("conanfile.txt", ""),
        ("conan.lock", ""),
        ("a.c", MAIN_C),
    ]);
    assert_eq!(state(&locked, "lockfile"), Some(ItemState::Present));
}

#[test]
fn an_unknown_language_says_which_files_were_seen() {
    let found = card(&[
        ("build.zig", ""),
        ("src/main.zig", ""),
        ("src/util.ZIG", ""),
        ("README.md", ""),
        ("LICENSE", ""),
        (".github/workflows/ci.yml", ""),
    ]);
    assert!(found.stacks.is_empty());
    assert_eq!(kinds(&found), [(".zig", 3), (".md", 1)]);
    assert!(card(&[]).seen.is_empty());
}

#[test]
fn a_folder_where_c_is_not_the_main_code_stays_with_the_package_above() {
    let found = card(&[
        ("go.mod", "module a\n"),
        ("main.go", ""),
        ("internal/bpf/Makefile", MAKE),
        ("internal/bpf/probe.c", MAIN_C),
        ("internal/bpf/bpf.go", ""),
        ("internal/bpf/bpf_test.go", ""),
    ]);
    assert_eq!(packages(&found), [(".", "go")]);
    assert_eq!(state(&found, "unit"), Some(ItemState::Present));
}

#[test]
fn one_c_file_among_code_of_a_stack_checks_do_not_know_is_not_a_c_project() {
    let projects: [(&str, &[&str]); 4] = [
        ("Makefile", &["mix.exs", "lib/a.ex", "c_src/nif.c"]),
        ("Makefile", &["requirements.txt", "app.py", "ext.c"]),
        ("CMakeLists.txt", &["a.zig", "b.zig", "shim.c"]),
        ("meson.build", &["lib/a.rb", "ext/a/a.c"]),
    ];
    for (build, sources) in projects {
        let mut files = vec![(build, MAKE)];
        files.extend(sources.iter().map(|path| (*path, "")));
        assert!(stacks(&card(&files)).is_empty(), "{sources:?}");
    }
}

#[test]
fn a_vendored_library_is_not_a_stack() {
    for folder in [
        "vendor",
        "third_party",
        "third-party",
        "thirdparty",
        "3rdparty",
        "deps",
        "external",
        "extern",
        "subprojects",
    ] {
        let make = format!("{folder}/zlib/Makefile");
        let source = format!("{folder}/zlib/zlib.c");
        let found = card(&[
            ("go.mod", "module a\n"),
            ("main.go", ""),
            (&make, MAKE),
            (&source, MAIN_C),
        ]);
        assert_eq!(stacks(&found), ["go"], "{folder}");
    }
}

#[test]
fn headers_alone_are_not_c_sources() {
    let app = card(&[
        ("Package.swift", ""),
        ("Sources/a.swift", ""),
        ("Makefile", MAKE),
        ("Frameworks/X.framework/Headers/a.h", ""),
        ("Frameworks/X.framework/Headers/b.h", ""),
        ("Frameworks/X.framework/Headers/c.hpp", ""),
    ]);
    assert_eq!(stacks(&app), ["swift"]);
    let headers = card(&[
        ("Makefile", MAKE),
        ("include/a.h", ""),
        ("include/b.hh", ""),
    ]);
    assert!(stacks(&headers).is_empty());
}

#[test]
fn a_vendored_build_file_does_not_count_for_the_project() {
    let found = card(&[
        ("Makefile", MAKE),
        ("a.c", MAIN_C),
        (
            "deps/lua/Makefile",
            "CFLAGS = -Wall -Wextra -fsanitize=address\ntest:\n",
        ),
        ("deps/lua/lua.c", MAIN_C),
        ("deps/lua/tests/t.c", MAIN_C),
    ]);
    assert_eq!(state(&found, "unit"), Some(ItemState::Missing));
    assert_eq!(state(&found, "lint"), Some(ItemState::Missing));
    assert_eq!(state(&found, "sanitizers"), Some(ItemState::Missing));
}

#[test]
fn a_parents_build_file_does_not_count_for_a_c_package_inside_another_stack() {
    let found = card(&[
        ("go.mod", "module a\n"),
        (
            "Makefile",
            "CFLAGS = -Wall -Wextra\ntest:\n\tgo test ./...\n",
        ),
        ("rules.mk", "CFLAGS += -fsanitize=address\n"),
        (".clang-format", "BasedOnStyle: LLVM\n"),
        ("a.go", ""),
        ("native/Makefile", MAKE),
        ("native/a.c", MAIN_C),
    ]);
    assert_eq!(packages(&found), [(".", "go"), ("native", "c")]);
    let native = |id: &str| package_state(&found, "native", id);
    assert_eq!(native("unit"), Some(ItemState::Missing));
    assert_eq!(native("lint"), Some(ItemState::Missing));
    assert_eq!(native("sanitizers"), Some(ItemState::Missing));
    assert_eq!(native("format"), Some(ItemState::Present));
}

#[test]
fn many_build_folders_under_a_root_that_is_not_c_are_read_in_one_pass() {
    let paths: Vec<String> = (0..40_000)
        .flat_map(|i| ["Makefile", "a.c", "a.py"].map(|name| format!("p{i}/{name}")))
        .collect();
    let files = MemFiles::new(&[]);
    let started = std::time::Instant::now();
    let found = packages::find(&paths, &files);
    let took = started.elapsed();
    assert!(found.is_empty(), "{}", found.len());
    assert!(took < std::time::Duration::from_secs(5), "{took:?}");
}

fn beside_python(files: &[(&str, &str)]) -> Scorecard {
    let scripts: Vec<String> = (0..12).map(|i| format!("scripts/{i}.py")).collect();
    let sources: Vec<String> = (0..10).map(|i| format!("lib/core/{i}.cpp")).collect();
    let mut all = files.to_vec();
    all.extend(scripts.iter().map(|path| (path.as_str(), "")));
    all.extend(sources.iter().map(|path| (path.as_str(), MAIN_C)));
    card(&all)
}

#[test]
fn a_cmake_or_meson_root_that_takes_in_a_c_folder_is_the_c_project() {
    let projects = [
        (
            "CMakeLists.txt",
            "set(CMAKE_CXX_FLAGS -Wextra)\nADD_SUBDIRECTORY(\"${CMAKE_CURRENT_SOURCE_DIR}/lib\")\nadd_test(NAME a COMMAND a)\n",
            "lib/CMakeLists.txt",
            "add_subdirectory(core EXCLUDE_FROM_ALL)\n",
            "lib/core/CMakeLists.txt",
        ),
        (
            "meson.build",
            "project('a', 'cpp', default_options: ['warning_level=3'])\nsubdir('lib')\ntest('a', exe)\n",
            "lib/meson.build",
            "subdir(\n  'core')\n",
            "lib/core/meson.build",
        ),
    ];
    for (root, root_text, middle, middle_text, leaf) in projects {
        let found = beside_python(&[(root, root_text), (middle, middle_text), (leaf, "")]);
        assert_eq!(packages(&found), [(".", "c")], "{root}");
        assert_eq!(state(&found, "lint"), Some(ItemState::Present), "{root}");
        assert_eq!(state(&found, "unit"), Some(ItemState::Present), "{root}");
    }
}

#[test]
fn a_root_that_does_not_take_in_the_c_folder_is_not_the_c_project() {
    for root_text in [
        "add_test(NAME a COMMAND a)\n",
        "# add_subdirectory(lib/core)\n",
        "add_subdirectory(third_party/z)\n",
        "my_add_subdirectory(lib/core)\n",
    ] {
        let found = beside_python(&[
            ("CMakeLists.txt", root_text),
            ("lib/core/CMakeLists.txt", ""),
            ("third_party/z/CMakeLists.txt", ""),
            ("third_party/z/z.c", MAIN_C),
        ]);
        assert_eq!(packages(&found), [("lib/core", "c")], "{root_text}");
    }
}

#[test]
fn another_stacks_files_in_a_c_package_still_count_for_the_package_above() {
    let found = card(&[
        ("go.mod", "module a\n"),
        ("main.go", ""),
        ("native/Makefile", MAKE),
        ("native/a.c", MAIN_C),
        ("native/b.c", ""),
        ("native/c.c", ""),
        ("native/native.go", ""),
        ("native/native_test.go", ""),
    ]);
    assert_eq!(packages(&found), [(".", "go"), ("native", "c")]);
    assert_eq!(package_state(&found, ".", "unit"), Some(ItemState::Present));
    assert_eq!(
        package_state(&found, "native", "unit"),
        Some(ItemState::Missing)
    );
}

#[test]
fn many_packages_and_files_are_scoped_in_one_pass() {
    let paths: Vec<String> = (0..600)
        .flat_map(|p| {
            (0..40)
                .map(move |i| format!("p{p}/f{i}.go"))
                .chain([format!("p{p}/go.mod")])
        })
        .collect();
    let listed: Vec<(&str, &str)> = paths.iter().map(|path| (path.as_str(), "")).collect();
    let files = MemFiles::new(&listed);
    let started = std::time::Instant::now();
    let found = scan("demo", &files, &NoSpawn);
    let took = started.elapsed();
    assert_eq!(found.packages.len(), 600);
    assert!(took < std::time::Duration::from_secs(10), "{took:?}");
}
