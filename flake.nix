{
  description = "Offline Watch Dogs 2 map exporter";
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];
      each = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
      manifest = builtins.fromTOML (builtins.readFile ./Cargo.toml);
    in {
      packages = each (pkgs: {
        default = pkgs.rustPlatform.buildRustPackage {
          pname = manifest.package.name;
          version = manifest.package.version;
          src = pkgs.lib.fileset.toSource {
            root = ./.;
            fileset = pkgs.lib.fileset.unions [ ./Cargo.toml ./Cargo.lock ./src ./config ./docs ];
          };
          cargoLock.lockFile = ./Cargo.lock;
          meta = {
            mainProgram = "wd2-map";
            license = pkgs.lib.licenses.gpl3Only;
          };
        };
      });
      devShells = each (pkgs: { default = import ./shell.nix { inherit pkgs; }; });
    };
}
