// SPDX-FileCopyrightText: 2027 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Lance `visura.exe` (même dossier) et le surveille comme un débogueur : à chaque erreur grave, écrit un fichier
//! d'analyse (`.dmp`) et une ligne de journal dans `analyses/<date>/`. Surveiller de l'extérieur est nécessaire : un arrêt
//! immédiat (0xC0000409) ne peut pas être intercepté par le programme lui-même.
//!
//! Arguments : `visual`, essai du réglage `WGPU_DX12_PRESENTATION_SYSTEM=visual` ; `verifier`, plantage volontaire d'un
//! second exemplaire de cet outil (`planter`), pour s'assurer que l'analyse s'écrit sur ce poste.

#![windows_subsystem = "windows"]

#[cfg(windows)]
mod windows;

#[cfg(windows)]
fn main() {
    windows::main();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Cet outil ne sert que sous Windows.");
}
