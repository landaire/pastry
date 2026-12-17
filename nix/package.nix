# Builds pastry with Buck2, as the devenv shell does. The Nix sandbox has no
# network, so the crates that Buck2 would download are fetched here from
# the checksums in Cargo.lock and handed to Buck2 as a local directory.
{
  lib,
  stdenv,
  fetchurl,
  runCommand,
  buck2,
  cacert,
  coreutils,
  llvmPackages,
  python3,
  rustc,
  tailwindcss_4,
}:

let
  lock = lib.importTOML ../third-party/rust/Cargo.lock;
  crates = builtins.filter (package: package ? checksum) lock.package;

  fetchCrate =
    package:
    fetchurl {
      name = "${package.name}-${package.version}.tar.gz";
      url = "https://static.crates.io/crates/${package.name}/${package.version}/download";
      sha256 = package.checksum;
    };

  crateSources = runCommand "pastry-crate-sources" { } ''
    mkdir -p $out
    ${lib.concatMapStringsSep "\n" (package: "tar -xzf ${fetchCrate package} -C $out") crates}
  '';

  buckConfig = ''
    [pastry]
      ar = ${llvmPackages.bintools-unwrapped}/bin/llvm-ar
      cc = ${llvmPackages.clang}/bin/clang
      cxx = ${llvmPackages.clang}/bin/clang++
      tailwindcss = ${tailwindcss_4}/bin/tailwindcss
      rust_opt_level = 3
      crate_sources = crate-sources

    # The Darwin sandbox denies FSEvents. A one-shot build needs no live
    # watching, so the crawler serves on every platform.
    [buck2]
      file_watcher = fs_hash_crawler
  '';
in
stdenv.mkDerivation {
  pname = "pastry";
  version = "0.1.0";

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../.buckconfig
      ../.buckroot
      ../build_defs
      ../crates
      ../third-party/rust/BUCK
      ../toolchains
    ];
  };

  # The Buck2 client reaches its daemon over a loopback TCP socket.
  __darwinAllowLocalNetworking = true;

  nativeBuildInputs = [
    buck2
    llvmPackages.clang
    llvmPackages.lld
    python3
    rustc
  ];

  buildPhase = ''
    runHook preBuild

    export HOME=$TMPDIR
    # Buck2 loads root certificates at startup even though nothing is downloaded.
    export SSL_CERT_FILE=${cacert}/etc/ssl/certs/ca-bundle.crt
    cp -r --no-preserve=mode ${crateSources} third-party/rust/crate-sources
    printf '%s' ${lib.escapeShellArg buckConfig} > .buckconfig.devenv

    # The prelude runs scripts through /usr/bin/env, which the sandbox lacks.
    # A copy of the prelude bundled with Buck2 is patched to use coreutils.
    buck2 expand-external-cell prelude
    buck2 kill
    sed -i '/^\[external_cells\]/d; /^  prelude = bundled/d' .buckconfig
    grep -rl /usr/bin/env prelude | xargs sed -i 's|/usr/bin/env|${coreutils}/bin/env|g'

    mkdir -p bin
    buck2 build --console simple //crates/pastry-server:pastry-server --out bin/pastry-server
    buck2 build --console simple //crates/pastry-cli:pastry --out bin/pastry
    buck2 kill

    runHook postBuild
  '';

  installPhase = ''
    runHook preInstall

    install -Dm755 -t $out/bin bin/pastry-server bin/pastry

    runHook postInstall
  '';

  meta = {
    description = "Paste files from the command line and view them in a browser";
    mainProgram = "pastry";
    platforms = lib.platforms.linux ++ [ "aarch64-darwin" ];
  };
}
