{
  lib,
  rustPlatform,
  pkg-config,
  wrapGAppsHook4,
  gtk4,
  libadwaita,
  glib,
  adwaita-icon-theme,
  gsettings-desktop-schemas,
}:
let
  appId = "io.github.Go08er.GlazeMyNumbersBaby";
  version = (lib.importTOML ../Cargo.toml).workspace.package.version;
  src = lib.cleanSource ../.;
in
rustPlatform.buildRustPackage {
  pname = "gmnb";
  inherit version src;
  cargoLock.lockFile = ../Cargo.lock;
  cargoBuildFlags = [ "-p" "gmnb" ];
  doCheck = false;
  # AWS-LC (rustls' cryptography, the currency rates' HTTPS) is compiled
  # in from the crate, as every other build of GMNB does, not taken from
  # nixpkgs: nixpkgs' cargo hook would otherwise demand its aws-lc
  # (AWS_LC_SYS_USE_SYSTEM=1).
  dontCargoUseSystemLibs = true;
  nativeBuildInputs = [
    pkg-config
    wrapGAppsHook4
  ];
  buildInputs = [
    gtk4
    libadwaita
    glib
    # wrapGAppsHook4 exports these on XDG_DATA_DIRS for the wrapped binary.
    adwaita-icon-theme
    gsettings-desktop-schemas
  ];
  postInstall = ''
    install -Dm644 packaging/${appId}.desktop -t $out/share/applications
    install -Dm644 packaging/${appId}.metainfo.xml -t $out/share/metainfo
    install -Dm644 packaging/icons/${appId}.svg -t $out/share/icons/hicolor/scalable/apps
    install -Dm644 LICENSE THIRD-PARTY-LICENSES.txt apps/gmnb/themes/aurora/fonts/OFL-Outfit.txt apps/gmnb/themes/dapple/fonts/OFL-YsabeauOffice.txt apps/gmnb/themes/glaze/fonts/OFL-ZenMaruGothic.txt apps/gmnb/themes/sprinkles/fonts/OFL-Jersey10.txt apps/gmnb/themes/swirls/credits/ColorMix.txt apps/dgmnb/assets/fonts/OFL-Inter.txt apps/dgmnb/assets/fonts/OFL-Noto.txt \
      -t $out/share/licenses/${appId}
  '';
  meta = {
    description = "GlazeMyNumbers,Baby: Windows Calculator ported to Rust, made pointlessly beautiful";
    homepage = "https://github.com/Go08er/GlazeMyNumbersBaby";
    # MIT code; the embedded Inter, Noto subsets, Outfit, Ysabeau Office, Zen Maru Gothic and
    # Jersey 10 are OFL-1.1; Swirls' swirl is
    # adapted from ly's ColorMix (WTFPL); the rest are the crates compiled in
    # (THIRD-PARTY-LICENSES.txt), wasmtime's and Cranelift's under Apache-2.0 WITH LLVM-exception.
    license = with lib.licenses; [
      mit
      ofl
      wtfpl
      asl20
      llvm-exception
      bsd3
      isc
      unicode-30
      zlib
      # webpki-roots' data; not in lib.licenses.
      {
        spdxId = "CDLA-Permissive-2.0";
        fullName = "Community Data License Agreement Permissive 2.0";
        url = "https://cdla.dev/permissive-2-0/";
        free = true;
      }
    ];
    mainProgram = "gmnb";
    platforms = lib.platforms.linux;
  };
}
