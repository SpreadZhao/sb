{
  description = "Second Brain Markdown reader";
  inputs.naw.url = "github:SpreadZhao/NAW";
  inputs.nixpkgs.follows = "naw/nixpkgs";
  outputs = { naw, nixpkgs, ... }:
    let
      workspace = naw.lib.mkWorkspace {
        packages = pkgs: with pkgs; [ cargo rustc rustfmt git git-annex nodejs ];
      };
    in workspace // {
      devShells = nixpkgs.lib.mapAttrs (system: shells:
        let pkgs = nixpkgs.legacyPackages.${system};
        in shells // {
          android = pkgs.mkShell {
            packages = with pkgs; [ cargo rustc rustfmt jdk21 ];
            SB_RUST_LIB_SRC = pkgs.rustPlatform.rustLibSrc;
            JAVA_HOME = pkgs.jdk21.home;
          };
        }
      ) workspace.devShells;
      packages = nixpkgs.lib.genAttrs [
        "x86_64-linux" "aarch64-linux" "aarch64-darwin"
      ] (system: let
        sb = nixpkgs.legacyPackages.${system}.callPackage ./package.nix { };
      in { inherit sb; default = sb; });
    };
}
