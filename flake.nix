{
  description = "Second Brain Markdown reader";
  inputs.naw.url = "github:SpreadZhao/NAW";
  inputs.nixpkgs.follows = "naw/nixpkgs";
  outputs = { naw, nixpkgs, ... }:
    naw.lib.mkWorkspace {
      packages = pkgs: with pkgs; [ cargo rustc rustfmt git git-annex nodejs ];
    } // {
      packages = nixpkgs.lib.genAttrs [
        "x86_64-linux" "aarch64-linux" "aarch64-darwin"
      ] (system: let
        sb = nixpkgs.legacyPackages.${system}.callPackage ./package.nix { };
      in { inherit sb; default = sb; });
    };
}
