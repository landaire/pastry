"""Rules for the first-party Rust crates."""

def pastry_rust_library(name, crate, deps = [], test_deps = [], mapped_srcs = {}):
    """A library crate and a test target for its unit tests.

    Unit tests compare against Insta snapshots in `src/**/snapshots`.
    """
    directory = package_name()

    native.rust_library(
        name = name,
        srcs = native.glob(["src/**/*.rs"]),
        crate = crate,
        crate_root = "src/lib.rs",
        mapped_srcs = mapped_srcs,
        deps = deps,
        visibility = ["PUBLIC"],
    )

    native.rust_test(
        name = name + "-test",
        srcs = native.glob(["src/**/*.rs", "src/**/*.snap"]),
        crate = crate,
        crate_root = "src/lib.rs",
        env = {"CARGO_MANIFEST_DIR": directory},
        # Tests run from the project root, so snapshots resolve to the source
        # tree rather than the build's copy of it.
        run_env = {"INSTA_WORKSPACE_ROOT": "."},
        mapped_srcs = mapped_srcs,
        deps = deps + test_deps + ["//third-party/rust:insta"],
    )

def pastry_rust_binary(name, crate, deps = [], test_deps = [], mapped_srcs = {}):
    """A binary crate and a test target for its unit tests."""
    directory = package_name()

    native.rust_binary(
        name = name,
        srcs = native.glob(["src/**/*.rs"]),
        crate = crate,
        crate_root = "src/main.rs",
        mapped_srcs = mapped_srcs,
        deps = deps,
        visibility = ["PUBLIC"],
    )

    native.rust_test(
        name = name + "-test",
        srcs = native.glob(["src/**/*.rs", "src/**/*.snap"]),
        crate = crate,
        crate_root = "src/main.rs",
        env = {"CARGO_MANIFEST_DIR": directory},
        # Tests run from the project root, so snapshots resolve to the source
        # tree rather than the build's copy of it.
        run_env = {"INSTA_WORKSPACE_ROOT": "."},
        mapped_srcs = mapped_srcs,
        deps = deps + test_deps + ["//third-party/rust:insta"],
    )
