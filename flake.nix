{
  description = "dss — Modular Ultima Online ECSR server emulator in Rust + Flecs";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-utils.url = "github:numtide/flake-utils";
  };

  outputs = { self, nixpkgs, flake-utils }:
    flake-utils.lib.eachDefaultSystem (system:
      let
        pkgs = import nixpkgs { inherit system; };
      in {
        devShells.default = pkgs.mkShell {
          nativeBuildInputs = with pkgs; [
            rustc
            cargo
            rustfmt
            clippy
            rust-analyzer
            cargo-deny
            cargo-fuzz
            mdbook
            stdenv.cc
            clang
            pkg-config
            mold
            gh
          ];

          shellHook = ''
            export CC="${pkgs.stdenv.cc}/bin/cc"
            export RUSTFLAGS="-C link-arg=-fuse-ld=mold"
          '';
        };
      });
}
