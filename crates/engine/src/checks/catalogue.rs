use super::model::{Layer, Stack};

#[derive(Debug, Clone, Copy)]
pub enum Src {
    Path(&'static str),
    Text(&'static str, &'static [&'static str]),
    Ci(&'static [&'static str]),
    CiLine(&'static [&'static str]),
    Header(&'static str, &'static [&'static str]),
    Code(&'static str, &'static str, &'static [&'static str]),
    TestTarget,
    Locked(&'static str, &'static str),
    Language,
    Features,
    Ratchet { run: bool },
    LinterLimit,
    TestLimit { every: bool },
    Later,
}

#[derive(Debug, Clone, Copy)]
pub struct Rule {
    pub stack: Option<Stack>,
    pub src: Src,
    pub full: bool,
    pub skip_tests: bool,
}

impl Rule {
    const fn half(self) -> Rule {
        Rule {
            full: false,
            ..self
        }
    }

    const fn no_tests(self) -> Rule {
        Rule {
            skip_tests: true,
            ..self
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ItemDef {
    pub id: &'static str,
    pub layer: Layer,
    pub core: bool,
    pub repo: bool,
    pub rules: &'static [Rule],
}

const ANY: Option<Stack> = None;
const RS: Option<Stack> = Some(Stack::Rust);
const TS: Option<Stack> = Some(Stack::TypeScript);
const PY: Option<Stack> = Some(Stack::Python);
const GO: Option<Stack> = Some(Stack::Go);
const DART: Option<Stack> = Some(Stack::Dart);
const SWIFT: Option<Stack> = Some(Stack::Swift);
const CC: Option<Stack> = Some(Stack::C);

pub const C_BUILD: &str = "Makefile|makefile|GNUmakefile|*.mk|CMakeLists.txt|*.cmake|meson.build";
const C_CODE: &str = "*.c|*.cc|*.cpp|*.cxx";

const fn path(stack: Option<Stack>, pattern: &'static str) -> Rule {
    Rule {
        stack,
        src: Src::Path(pattern),
        full: true,
        skip_tests: false,
    }
}

const fn text(
    stack: Option<Stack>,
    pattern: &'static str,
    needles: &'static [&'static str],
) -> Rule {
    Rule {
        stack,
        src: Src::Text(pattern, needles),
        full: true,
        skip_tests: false,
    }
}

const fn ci(stack: Option<Stack>, needles: &'static [&'static str]) -> Rule {
    Rule {
        stack,
        src: Src::Ci(needles),
        full: true,
        skip_tests: false,
    }
}

const fn ci_line(stack: Option<Stack>, needles: &'static [&'static str]) -> Rule {
    Rule {
        stack,
        src: Src::CiLine(needles),
        full: true,
        skip_tests: false,
    }
}

const fn header(
    stack: Option<Stack>,
    pattern: &'static str,
    needles: &'static [&'static str],
) -> Rule {
    Rule {
        stack,
        src: Src::Header(pattern, needles),
        full: true,
        skip_tests: false,
    }
}

const fn code(
    stack: Option<Stack>,
    pattern: &'static str,
    marker: &'static str,
    needles: &'static [&'static str],
) -> Rule {
    Rule {
        stack,
        src: Src::Code(pattern, marker, needles),
        full: true,
        skip_tests: false,
    }
}

const fn test_target(stack: Option<Stack>) -> Rule {
    Rule {
        stack,
        src: Src::TestTarget,
        full: true,
        skip_tests: false,
    }
}

const fn locked(stack: Option<Stack>, manifests: &'static str, locks: &'static str) -> Rule {
    Rule {
        stack,
        src: Src::Locked(manifests, locks),
        full: true,
        skip_tests: false,
    }
}

const fn language(stack: Option<Stack>) -> Rule {
    Rule {
        stack,
        src: Src::Language,
        full: true,
        skip_tests: false,
    }
}

const FEATURES: Rule = Rule {
    stack: None,
    src: Src::Features,
    full: true,
    skip_tests: false,
};

const fn whole(src: Src) -> Rule {
    Rule {
        stack: None,
        src,
        full: true,
        skip_tests: false,
    }
}

const LATER: Rule = Rule {
    stack: None,
    src: Src::Later,
    full: false,
    skip_tests: false,
};

const fn item(id: &'static str, layer: Layer, core: bool, rules: &'static [Rule]) -> ItemDef {
    ItemDef {
        id,
        layer,
        core,
        repo: false,
        rules,
    }
}

const fn repo(id: &'static str, layer: Layer, core: bool, rules: &'static [Rule]) -> ItemDef {
    ItemDef {
        id,
        layer,
        core,
        repo: true,
        rules,
    }
}

const MANIFESTS: &str = "Cargo.toml|package.json|pyproject.toml|setup.cfg|requirements*.txt|go.mod|pubspec.yaml|Package.swift";

pub const CATALOGUE: &[ItemDef] = &[
    repo(
        "build-entry",
        Layer::Shape,
        true,
        &[path(
            ANY,
            "/Cargo.toml|/package.json|/pyproject.toml|/go.mod|/go.work|/pubspec.yaml|/Package.swift|/Makefile|/makefile|/GNUmakefile|/CMakeLists.txt|/meson.build|/justfile|/Justfile|/Taskfile.yml|/BUILD.bazel|/MODULE.bazel|/WORKSPACE|/flake.nix|/melos.yaml|/pnpm-workspace.yaml|/turbo.json|/nx.json",
        )],
    ),
    repo(
        "agent-index",
        Layer::Shape,
        true,
        &[path(
            ANY,
            "/AGENTS.md|/CLAUDE.md|/GEMINI.md|/.github/copilot-instructions.md",
        )],
    ),
    repo(
        "feature-map",
        Layer::Shape,
        false,
        &[
            path(ANY, "*feature-map.md|*feature_map.md|/FEATURES.md"),
            path(ANY, "/ARCHITECTURE.md|/docs/architecture.md").half(),
        ],
    ),
    repo(
        "file-size-limit",
        Layer::Shape,
        false,
        &[
            whole(Src::Ratchet { run: true }),
            whole(Src::LinterLimit),
            whole(Src::Ratchet { run: false }).half(),
            text(
                ANY,
                "clippy.toml|.clippy.toml|Cargo.toml|eslint.config.*|.eslintrc*|.swiftlint.yml|pyproject.toml|.pylintrc|.golangci.yml|.golangci.yaml|analysis_options.yaml",
                &["too_many_lines", "too-many-lines", "max-lines", "file_length", "max-module-lines"],
            )
            .half(),
        ],
    ),
    item(
        "format",
        Layer::Static,
        true,
        &[
            path(RS, "rustfmt.toml|.rustfmt.toml"),
            ci(RS, &["cargo fmt", "rustfmt"]),
            path(TS, ".prettierrc*|prettier.config.*|biome.json|biome.jsonc|dprint.json"),
            text(TS, "package.json", &["\"prettier\"", "\"@biomejs/biome\""]),
            text(PY, "pyproject.toml|ruff.toml|.ruff.toml", &["[tool.ruff.format]", "[tool.black]", "[format]"]),
            ci(PY, &["ruff format", "black "]),
            ci(GO, &["gofmt", "gofumpt", "goimports"]),
            text(GO, ".golangci.yml|.golangci.yaml", &["gofmt", "gofumpt", "goimports"]),
            ci(DART, &["dart format", "flutter format"]),
            path(DART, "analysis_options.yaml").half(),
            path(SWIFT, ".swift-format|.swiftformat"),
            ci(SWIFT, &["swift-format", "swiftformat"]),
            path(CC, ".clang-format|_clang-format|uncrustify.cfg|.uncrustify.cfg|.astylerc"),
            ci(CC, &["clang-format", "uncrustify"]),
            code(CC, C_BUILD, "#", &["clang-format"]),
        ],
    ),
    item(
        "lint",
        Layer::Static,
        true,
        &[
            ci(RS, &["clippy"]),
            text(RS, "Cargo.toml", &["[lints", "[workspace.lints"]),
            path(RS, "clippy.toml|.clippy.toml"),
            path(TS, "eslint.config.*|.eslintrc*|biome.json|biome.jsonc|.oxlintrc.json"),
            text(TS, "package.json", &["\"eslint\"", "\"oxlint\""]),
            text(PY, "pyproject.toml|setup.cfg", &["[tool.ruff", "[tool.pylint", "[flake8]"]),
            path(PY, "ruff.toml|.ruff.toml|.flake8|.pylintrc"),
            path(GO, ".golangci.yml|.golangci.yaml|.golangci.toml"),
            ci(GO, &["go vet", "staticcheck", "golangci-lint"]),
            text(DART, "pubspec.yaml|analysis_options.yaml", &["flutter_lints", "lints:", "very_good_analysis", "package:lints/"]),
            path(SWIFT, ".swiftlint.yml|.swiftlint.yaml"),
            ci(SWIFT, &["swiftlint"]),
            code(
                CC,
                C_BUILD,
                "#",
                &["-Wextra", "/W4", "warning_level=2", "warning_level=3", "warning_level=everything"],
            ),
            ci(CC, &["-Wextra", "clang-tidy", "cppcheck"]),
            path(CC, ".clang-tidy"),
            code(CC, C_BUILD, "#", &["-Wall", "/W3"]).half(),
        ],
    ),
    item(
        "types",
        Layer::Static,
        true,
        &[
            language(RS),
            language(GO),
            language(DART),
            language(SWIFT),
            language(CC),
            text(TS, "tsconfig*.json", &["\"strict\": true", "\"strict\":true"]),
            path(TS, "tsconfig*.json").half(),
            path(PY, "mypy.ini|.mypy.ini|pyrightconfig.json"),
            text(PY, "pyproject.toml|setup.cfg", &["[tool.mypy", "[tool.pyright", "[mypy]"]),
            ci(PY, &["mypy", "pyright"]),
            path(PY, "py.typed").half(),
        ],
    ),
    item(
        "strict-concurrency",
        Layer::Static,
        false,
        &[
            code(
                SWIFT,
                "Package.swift",
                "//",
                &["(\"StrictConcurrency\")", "-strict-concurrency=complete"],
            ),
            header(SWIFT, "Package.swift", &["//swift-tools-version:6"]),
            code(
                SWIFT,
                "*.pbxproj",
                "//",
                &["SWIFT_STRICT_CONCURRENCY = complete;", "SWIFT_VERSION = 6"],
            ),
        ],
    ),
    item(
        "import-boundaries",
        Layer::Static,
        false,
        &[
            text(RS, "deny.toml", &["[bans]"]),
            path(TS, ".dependency-cruiser.*"),
            text(TS, "eslint.config.*|.eslintrc*", &["no-restricted-paths", "no-restricted-imports", "enforce-module-boundaries"]),
            path(PY, ".importlinter"),
            text(PY, "pyproject.toml|setup.cfg", &["importlinter"]),
            text(GO, ".golangci.yml|.golangci.yaml", &["depguard"]),
            text(DART, "pubspec.yaml|analysis_options.yaml", &["import_lint"]),
        ],
    ),
    item(
        "dead-code",
        Layer::Static,
        false,
        &[
            ci(RS, &["cargo udeps", "cargo-udeps", "cargo machete", "cargo-machete", "cargo shear"]),
            text(RS, "Cargo.toml", &["unused_crate_dependencies"]),
            path(TS, "knip.json|knip.jsonc|knip.ts|.knip.json"),
            text(TS, "package.json", &["\"knip\"", "\"ts-prune\"", "\"ts-unused-exports\""]),
            text(PY, "pyproject.toml|.pre-commit-config.yaml|requirements*.txt", &["vulture"]),
            ci(PY, &["vulture"]),
            ci(GO, &["deadcode"]),
            text(GO, ".golangci.yml|.golangci.yaml", &["unused"]),
            text(DART, "analysis_options.yaml", &["check-unused-code", "check-unused-files"]),
            path(SWIFT, ".periphery.yml"),
            ci(SWIFT, &["periphery"]),
        ],
    ),
    item(
        "dependency-policy",
        Layer::Static,
        false,
        &[
            path(ANY, "/.github/dependabot.yml|/.github/dependabot.yaml|/renovate.json|/.renovaterc*|/.github/renovate.json"),
            path(RS, "deny.toml"),
            ci(RS, &["cargo deny", "cargo audit", "cargo-deny"]),
            ci(TS, &["npm audit", "pnpm audit", "yarn audit", "osv-scanner"]),
            ci(PY, &["pip-audit", "safety check", "osv-scanner"]),
            ci(GO, &["govulncheck", "osv-scanner"]),
            ci(DART, &["osv-scanner"]),
        ],
    ),
    item(
        "unit",
        Layer::Tests,
        true,
        &[
            path(RS, "*_tests.rs|*_test.rs|/tests/*.rs"),
            text(RS, "*.rs", &["#[test]", "#[cfg(test)]", "#[tokio::test"]),
            path(TS, "*.test.ts|*.test.tsx|*.spec.ts|*.spec.tsx|*.test.js|*.spec.js|*.test.mjs|*/__tests__/*"),
            path(PY, "test_*.py|*_test.py|/tests/*.py"),
            path(GO, "*_test.go"),
            path(DART, "*_test.dart"),
            path(SWIFT, "*Tests.swift|*Test.swift|/Tests/*.swift"),
            test_target(CC),
            path(
                CC,
                "test_*.c|*_test.c|*_tests.c|test_*.cc|*_test.cc|*_tests.cc|*_unittest.cc|test_*.cpp|*_test.cpp|*_tests.cpp|/tests/*.c|/tests/*.cc|/tests/*.cpp|/tests/*.cxx|/test/*.c|/test/*.cc|/test/*.cpp|/test/*.cxx",
            ),
        ],
    ),
    item(
        "integration",
        Layer::Tests,
        false,
        &[
            path(RS, "/tests/*.rs"),
            path(TS, "playwright.config.*|cypress.config.*|*.e2e.ts|*.e2e-spec.ts|*/e2e/*|*.integration.test.*"),
            path(PY, "*/integration/*.py|*/integration_tests/*.py"),
            text(GO, "*_test.go", &["//go:build integration", "+build integration"]),
            path(GO, "*/integration/*_test.go"),
            path(DART, "/integration_test/*"),
            path(SWIFT, "*UITests*|*IntegrationTests*"),
        ],
    ),
    item(
        "golden",
        Layer::Tests,
        false,
        &[
            path(ANY, "*.snap|*/__snapshots__/*|*/golden/*|*/goldens/*|*.golden"),
            text(RS, "Cargo.toml", &["insta"]),
            text(TS, "*.test.ts|*.test.tsx|*.spec.ts|*.test.js", &["toMatchSnapshot", "toMatchInlineSnapshot"]),
            text(PY, MANIFESTS, &["syrupy", "pytest-snapshot"]),
            text(DART, "*_test.dart", &["matchesGoldenFile"]),
            text(SWIFT, "Package.swift", &["swift-snapshot-testing", "SnapshotTesting"]),
        ],
    ),
    item(
        "property",
        Layer::Tests,
        false,
        &[
            text(RS, "Cargo.toml", &["proptest", "quickcheck"]),
            text(TS, "package.json", &["\"fast-check\""]),
            text(PY, MANIFESTS, &["hypothesis"]),
            text(GO, "go.mod", &["pgregory.net/rapid", "gopter"]),
            text(DART, "pubspec.yaml", &["glados"]),
            text(SWIFT, "Package.swift", &["SwiftCheck"]),
        ],
    ),
    item(
        "fuzz",
        Layer::Tests,
        false,
        &[
            path(RS, "/fuzz/Cargo.toml"),
            text(RS, "Cargo.toml", &["cargo-fuzz", "libfuzzer-sys", "afl"]),
            text(GO, "*_test.go", &["func Fuzz"]),
            text(PY, MANIFESTS, &["atheris"]),
            text(TS, "package.json", &["jazzer"]),
            text(SWIFT, "Package.swift", &["-sanitize=fuzzer", "libFuzzer"]),
            text(CC, C_CODE, &["LLVMFuzzerTestOneInput"]),
        ],
    ),
    item(
        "mutation",
        Layer::Tests,
        false,
        &[
            path(RS, "mutants.toml|/.cargo/mutants.toml"),
            ci(RS, &["cargo mutants", "cargo-mutants"]),
            path(TS, "stryker.conf.*|stryker.config.*"),
            text(PY, "pyproject.toml|setup.cfg", &["mutmut"]),
            ci(PY, &["mutmut", "cosmic-ray"]),
            path(GO, ".gremlins.yaml|.gremlins.yml"),
            ci(GO, &["go-mutesting", "gremlins"]),
            text(DART, "pubspec.yaml", &["mutation_test"]),
            path(SWIFT, "muter.conf.yml"),
        ],
    ),
    item(
        "race",
        Layer::Tests,
        false,
        &[ci_line(GO, &["go test", " -race"])],
    ),
    item(
        "sanitizers",
        Layer::Tests,
        false,
        &[
            code(
                CC,
                C_BUILD,
                "#",
                &[
                    "-fsanitize=address",
                    "-fsanitize=undefined",
                    "-fsanitize=thread",
                    "-fsanitize=memory",
                    "b_sanitize=address",
                    "b_sanitize=undefined",
                    "b_sanitize=thread",
                ],
            ),
            ci(
                CC,
                &[
                    "-fsanitize=address",
                    "-fsanitize=undefined",
                    "-fsanitize=thread",
                    "b_sanitize=address",
                    "b_sanitize=undefined",
                    "b_sanitize=thread",
                ],
            ),
        ],
    ),
    repo(
        "test-time-limit",
        Layer::Tests,
        false,
        &[
            whole(Src::TestLimit { every: true }),
            whole(Src::TestLimit { every: false }).half(),
        ],
    ),
    repo(
        "contract",
        Layer::Tests,
        false,
        &[
            path(ANY, "*.pact.json|*/pacts/*.json"),
            path(ANY, "openapi.yaml|openapi.yml|openapi.json|*.schema.json").half(),
        ],
    ),
    repo(
        "walkthroughs",
        Layer::Tests,
        false,
        &[FEATURES, path(ANY, "/.notchling/features.json").half()],
    ),
    repo(
        "formal",
        Layer::Formal,
        false,
        &[
            path(ANY, "*.tla|*.lean|lakefile.lean|lakefile.toml|*.als|*.dfy|*.smt2"),
            text(ANY, "*.rs", &["#[kani::proof]", "kani::proof"]),
            text(ANY, "*.py", &["import z3", "from z3 "]),
        ],
    ),
    item(
        "assertions",
        Layer::Runtime,
        false,
        &[
            text(RS, "*.rs", &["debug_assert!", "assert!("]).no_tests(),
            text(TS, "*.ts|*.tsx", &["invariant(", "console.assert("]).no_tests(),
            text(PY, "*.py", &["    assert "]).no_tests(),
            text(GO, "*.go", &["panic(\"invariant", "assert."]).no_tests(),
            text(DART, "*.dart", &["assert("]).no_tests(),
            text(SWIFT, "*.swift", &["precondition(", "assert("]).no_tests(),
            text(CC, "*.c|*.cc|*.cpp|*.cxx|*.h|*.hpp", &["assert("]).no_tests(),
        ],
    ),
    item(
        "tracing",
        Layer::Runtime,
        false,
        &[
            text(RS, "Cargo.toml", &["tracing", "opentelemetry"]),
            text(TS, "package.json", &["@opentelemetry/", "dd-trace", "@sentry/"]),
            text(PY, MANIFESTS, &["opentelemetry", "sentry-sdk", "ddtrace"]),
            text(GO, "go.mod", &["go.opentelemetry.io", "github.com/getsentry/sentry-go"]),
            text(DART, "pubspec.yaml", &["sentry_flutter", "sentry:", "opentelemetry"]),
            text(SWIFT, "Package.swift", &["swift-distributed-tracing", "opentelemetry-swift", "sentry-cocoa"]),
        ],
    ),
    repo(
        "record-replay",
        Layer::Runtime,
        false,
        &[
            path(ANY, "*/recordings/*|*/cassettes/*|*.har"),
            text(ANY, MANIFESTS, &["vcrpy", "pytest-recording", "@pollyjs", "\"nock\"", "go-vcr"]),
        ],
    ),
    repo(
        "feature-flags",
        Layer::Runtime,
        false,
        &[text(
            ANY,
            MANIFESTS,
            &["launchdarkly", "unleash", "flagsmith", "growthbook", "openfeature", "OpenFeature"],
        )],
    ),
    repo(
        "ci-gate",
        Layer::Loop,
        true,
        &[
            text(ANY, "/.github/workflows/*.yml|/.github/workflows/*.yaml", &["pull_request"]),
            path(ANY, "/.gitlab-ci.yml|/.circleci/config.yml|/bitbucket-pipelines.yml|/azure-pipelines.yml|/.buildkite/*"),
            path(ANY, "/.github/workflows/*.yml|/.github/workflows/*.yaml").half(),
        ],
    ),
    item(
        "lockfile",
        Layer::Loop,
        true,
        &[
            path(RS, "Cargo.lock"),
            path(TS, "package-lock.json|pnpm-lock.yaml|yarn.lock|bun.lockb|bun.lock|npm-shrinkwrap.json"),
            path(PY, "poetry.lock|uv.lock|Pipfile.lock|pdm.lock"),
            path(PY, "requirements*.txt").half(),
            path(GO, "go.sum"),
            path(DART, "pubspec.lock"),
            path(SWIFT, "Package.resolved"),
            locked(CC, "conanfile.txt|conanfile.py|vcpkg.json", "conan.lock"),
            text(CC, "vcpkg.json|vcpkg-configuration.json", &["builtin-baseline", "\"baseline\""]),
        ],
    ),
    item(
        "hermetic",
        Layer::Loop,
        false,
        &[
            path(ANY, "/flake.nix|/MODULE.bazel|/WORKSPACE|/WORKSPACE.bazel|/.devcontainer/devcontainer.json"),
            ci(RS, &["--locked", "--frozen"]),
            ci(TS, &["npm ci", "--frozen-lockfile", "--immutable"]),
            ci(PY, &["--locked", "--frozen", "--require-hashes"]),
            ci(GO, &["go mod verify", "-mod=readonly"]),
            ci(DART, &["--enforce-lockfile"]),
            ci(SWIFT, &["-resolved-file", "--only-use-versions-from-resolved-file"]),
        ],
    ),
    item(
        "toolchain-pin",
        Layer::Loop,
        false,
        &[
            path(ANY, ".tool-versions|mise.toml|.mise.toml"),
            path(RS, "rust-toolchain.toml|rust-toolchain"),
            path(TS, ".nvmrc|.node-version"),
            text(TS, "package.json", &["\"packageManager\""]),
            path(PY, ".python-version"),
            text(PY, "pyproject.toml", &["requires-python"]).half(),
            text(GO, "go.mod", &["toolchain go"]),
            path(DART, ".fvmrc|/.fvm/fvm_config.json"),
            path(SWIFT, ".swift-version"),
            text(SWIFT, "Package.swift", &["swift-tools-version"]).half(),
        ],
    ),
    repo("fast-loop", Layer::Loop, false, &[LATER]),
    repo(
        "rules",
        Layer::Judgment,
        true,
        &[
            path(ANY, "/.claude/rules/*|/.cursor/rules/*|/.cursorrules|/.windsurfrules|/docs/rules.md"),
            path(ANY, "/AGENTS.md|/CLAUDE.md|/GEMINI.md").half(),
        ],
    ),
    repo(
        "skills",
        Layer::Judgment,
        false,
        &[path(ANY, "*/SKILL.md|/.claude/commands/*|/.claude/agents/*")],
    ),
    repo(
        "review",
        Layer::Judgment,
        false,
        &[
            path(ANY, "/CODEOWNERS|/.github/CODEOWNERS|/docs/CODEOWNERS|/.coderabbit.yaml"),
            text(ANY, "/.github/workflows/*.yml|/.github/workflows/*.yaml", &["claude-code-action", "pull_request_review"]),
        ],
    ),
    repo(
        "rules-evaluated",
        Layer::Judgment,
        false,
        &[path(ANY, "/.notchling/evals/*")],
    ),
];

pub fn item_def(id: &str) -> Option<&'static ItemDef> {
    CATALOGUE.iter().find(|d| d.id == id)
}
