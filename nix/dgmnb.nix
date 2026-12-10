{
  lib,
  stdenv,
  rustPlatform,
  pkg-config,
  patchelf,
  wayland,
  libxkbcommon,
}:
let
  appId = "io.github.Go08er.DontGlazeMyNumbersBaby";
  # Loaded at run time rather than linked.
  runtimeLibs = [
    libxkbcommon
    wayland
  ];
in
rustPlatform.buildRustPackage {
  pname = "dgmnb";
  version = (lib.importTOML ../Cargo.toml).workspace.package.version;
  src = lib.cleanSource ../.;
  cargoLock.lockFile = ../Cargo.lock;
  cargoBuildFlags = [
    "-p"
    "dgmnb"
  ];
  # The workspace's size-optimised profile (see Cargo.toml).
  buildType = "lean";
  doCheck = false;
  # AWS-LC (rustls' cryptography, the currency rates' HTTPS) is compiled
  # in from the crate, as every other build of GMNB does, not taken from
  # nixpkgs: nixpkgs' cargo hook would otherwise demand its aws-lc
  # (AWS_LC_SYS_USE_SYSTEM=1).
  dontCargoUseSystemLibs = true;
  nativeBuildInputs = [
    pkg-config
    patchelf
  ];
  buildInputs = [
    wayland
    libxkbcommon
  ];
  postInstall = ''
    install -Dm644 packaging/${appId}.desktop -t $out/share/applications
    install -Dm644 packaging/${appId}.metainfo.xml -t $out/share/metainfo
    install -Dm644 packaging/icons/${appId}.svg -t $out/share/icons/hicolor/scalable/apps
    install -Dm644 LICENSE THIRD-PARTY-LICENSES.txt apps/dgmnb/assets/fonts/OFL-Inter.txt \
      apps/dgmnb/assets/fonts/OFL-Noto.txt apps/dgmnb/assets/LICENSE-smithay-clipboard.txt \
      -t $out/share/licenses/${appId}
  '';
  postFixup = ''
    patchelf --add-rpath ${lib.makeLibraryPath runtimeLibs} $out/bin/dgmnb
  '';
  meta = {
    description = "Don't Glaze My Numbers, Baby: the lean, software-drawn twin of GMNB";
    homepage = "https://github.com/Go08er/GlazeMyNumbersBaby";
    # MIT code; the embedded Inter and Noto subsets are OFL-1.1; KDE's blur
    # protocol built into it (blur.xml) is LGPL-2.1-or-later; winit's and
    # cursor-icon's keys and cursors, from W3C specifications, are
    # W3C-20150513; the rest are the crates compiled in
    # (THIRD-PARTY-LICENSES.txt).
    license = with lib.licenses; [
      mit
      ofl
      asl20
      bsd2
      bsd3
      isc
      unicode-30
      zlib
      lgpl21Plus
      # winit's and cursor-icon's W3C notices; not in lib.licenses.
      {
        spdxId = "W3C-20150513";
        fullName = "W3C Software Notice and Document License (2015-05-13)";
        url = "https://www.w3.org/copyright/software-license-2015/";
        free = true;
      }
      # webpki-roots' data; not in lib.licenses.
      {
        spdxId = "CDLA-Permissive-2.0";
        fullName = "Community Data License Agreement Permissive 2.0";
        url = "https://cdla.dev/permissive-2-0/";
        free = true;
      }
    ];
    mainProgram = "dgmnb";
    platforms = lib.platforms.linux;
  };
}
