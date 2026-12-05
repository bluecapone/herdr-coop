{
  description = "herdr-coop: coop, the coopdinator's task queue and delegate fleet";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { nixpkgs, ... }:
    let
      forAllSystems = f: nixpkgs.lib.genAttrs [ "x86_64-linux" "aarch64-linux" ]
        (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = forAllSystems (pkgs: rec {
        coop = pkgs.rustPlatform.buildRustPackage {
          pname = "coop";
          version = "0.1.0";
          # coop add embeds the coordinator skill's ticket template, which lives outside the crate
          src = pkgs.lib.fileset.toSource {
            root = ./.;
            fileset = pkgs.lib.fileset.unions [
              ./coop/Cargo.toml
              ./coop/Cargo.lock
              ./coop/src
              ./coop/tests
              ./omp/skills/coopdinator/ticket-template.md
            ];
          };
          cargoRoot = "coop";
          buildAndTestSubdir = "coop";
          cargoLock.lockFile = ./coop/Cargo.lock;
          nativeCheckInputs = [ pkgs.git ];
        };
        default = coop;
      });

      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell {
          packages = with pkgs; [ cargo rustc clippy rustfmt rust-analyzer ];
        };
      });
    };
}
