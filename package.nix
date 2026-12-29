{ lib, rustPlatform, importNpmLock, nodejs, makeWrapper, bash }:
let
  manifest = builtins.fromTOML (builtins.readFile ./Cargo.toml);
  npmSources = importNpmLock { npmRoot = ./tools; };
in
rustPlatform.buildRustPackage {
  pname = "sb";
  inherit (manifest.package) version;
  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [ ./Cargo.toml ./Cargo.lock ./build.rs ./crates/markdown ./crates/search ./crates/vault ./src ./tests ./tools ];
  };
  cargoLock.lockFile = ./Cargo.lock;
  nativeBuildInputs = [ nodejs makeWrapper ];
  postPatch = ''
    cp ${npmSources}/package{,-lock}.json tools/
    export npm_config_cache="$TMPDIR/npm-cache"
    export npm_config_offline=true
  '';
  postInstall = ''
    wrapProgram "$out/bin/sb" --prefix PATH : ${lib.makeBinPath [ bash ]}
  '';
  meta = {
    description = "Local CommonMark note reader and query tool";
    homepage = manifest.package.repository;
    license = lib.licenses.mit;
    mainProgram = "sb";
    platforms = lib.platforms.linux ++ lib.platforms.darwin;
  };
}
