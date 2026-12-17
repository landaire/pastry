{ config, pkgs, ... }:

let
  # Included by .buckconfig through the .buckconfig.devenv copy that
  # enterShell maintains.
  buckConfig = pkgs.writeText "pastry-buckconfig" ''
    [pastry]
      ar = ${pkgs.llvmPackages.bintools-unwrapped}/bin/llvm-ar
      cc = ${pkgs.llvmPackages.clang}/bin/clang
      cxx = ${pkgs.llvmPackages.clang}/bin/clang++
      tailwindcss = ${pkgs.tailwindcss_4}/bin/tailwindcss
  '';
in
{
  languages.rust.enable = true;

  packages = [
    pkgs.age
    pkgs.ffmpeg-headless
    pkgs.buck2
    pkgs.llvmPackages.clang
    pkgs.llvmPackages.lld
    pkgs.reindeer
    pkgs.tailwindcss_4
  ];

  enterShell = ''
    # Buck does not follow a symlinked include, so the file is copied.
    rm -f "$DEVENV_ROOT/.buckconfig.devenv"
    cat ${buckConfig} > "$DEVENV_ROOT/.buckconfig.devenv"
  '';

  # `devenv up` runs the server against a data directory in the devenv
  # state, with file contents on local disk and a generated master token.
  processes.pastry-server.exec = ''
    state="${config.env.DEVENV_STATE}/pastry"
    mkdir -p "$state"
    if [ ! -s "$state/master-token" ]; then
      (umask 077 && head -c 24 /dev/urandom | base64 > "$state/master-token")
    fi
    exec buck2 run //crates/pastry-server:pastry-server -- \
      --listen 127.0.0.1:8080 \
      --data-dir "$state" \
      --master-token-file "$state/master-token" \
      --ffmpeg ${pkgs.ffmpeg-headless}/bin/ffmpeg
  '';
}
