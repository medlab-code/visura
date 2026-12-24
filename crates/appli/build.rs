// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Vérifie que l'écran d'accueil affiche la version de `Cargo.toml` : à chaque montée en version, la compilation
//! échoue tant que `assets/composer-accueil.py` n'a pas été relancé.
//! Sous Windows, intègre également les icônes du programme et de ses fichiers, les métadonnées et le manifeste Windows 10/11.

const ACCUEIL: &str = "../../assets/planche-accueil-nuit.svg";
const ICONE_WINDOWS: &str = "../../assets/icone.ico";
/// Icône des fichiers « .visura », numéro 2 dans l'exécutable (`src/dossier/association.rs`).
const ICONE_DOSSIER: &str = "../../assets/icone-dossier.ico";

const MANIFESTE_WINDOWS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="Visura" version="1.0.0.0" processorArchitecture="amd64"/>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <!-- Windows 10 et Windows 11 -->
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
    </windowsSettings>
  </application>
</assembly>
"#;

fn main() {
    println!("cargo::rerun-if-changed={ACCUEIL}");
    let version = std::env::var("CARGO_PKG_VERSION").expect("version fournie par Cargo");
    let svg = std::fs::read_to_string(ACCUEIL).expect("écran d'accueil lisible");
    assert!(
        svg.contains(&format!("data-version=\"{version}\"")),
        "L'écran d'accueil n'affiche pas la version {version} de Cargo.toml : relancer assets/composer-accueil.py."
    );

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo::rerun-if-changed={ICONE_WINDOWS}");
        println!("cargo::rerun-if-changed={ICONE_DOSSIER}");
        let mut res = winresource::WindowsResource::new();
        res.set_icon(ICONE_WINDOWS)
            .set_icon_with_id(ICONE_DOSSIER, "2")
            .set("ProductName", "Visura")
            .set(
                "FileDescription",
                "Visura — Photos Panoramax d'un département sur la carte de l'IGN",
            )
            .set(
                "LegalCopyright",
                "© 2026 Cédric COCHART — GNU GPL v2 ou ultérieure",
            )
            .set_manifest(MANIFESTE_WINDOWS);
        res.compile()
            .expect("la compilation des ressources Windows réussit");
    }
}
