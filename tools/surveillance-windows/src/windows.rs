// SPDX-FileCopyrightText: 2027 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

use std::collections::{BTreeMap, HashSet};
use std::ffi::c_void;
use std::fs::File;
use std::io::{self, Write};
use std::mem::zeroed;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::ptr::null;

use windows_sys::Win32::Foundation::{
    CloseHandle, DBG_CONTINUE, DBG_EXCEPTION_NOT_HANDLED, HANDLE, NTSTATUS, SYSTEMTIME,
};
use windows_sys::Win32::Storage::FileSystem::GetFinalPathNameByHandleW;
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, CONTEXT_ALL_AMD64, CREATE_PROCESS_DEBUG_EVENT, ContinueDebugEvent, DEBUG_EVENT,
    DebugSetProcessKillOnExit, EXCEPTION_DEBUG_EVENT, EXCEPTION_DEBUG_INFO, EXCEPTION_POINTERS,
    EXIT_PROCESS_DEBUG_EVENT, GetThreadContext, LOAD_DLL_DEBUG_EVENT,
    MINIDUMP_EXCEPTION_INFORMATION, MiniDumpIgnoreInaccessibleMemory, MiniDumpWithDataSegs,
    MiniDumpWithHandleData, MiniDumpWithIndirectlyReferencedMemory, MiniDumpWithThreadInfo,
    MiniDumpWithUnloadedModules, MiniDumpWriteDump, RaiseException, UNLOAD_DLL_DEBUG_EVENT,
    WaitForDebugEventEx,
};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::{
    DEBUG_ONLY_THIS_PROCESS, INFINITE, OpenThread, THREAD_GET_CONTEXT, THREAD_QUERY_INFORMATION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_OK, MessageBoxW};

/// Erreurs dont on écrit l'analyse dès qu'elles surviennent, même si un pilote graphique les rattrape ensuite : accès
/// mémoire interdit, instruction invalide, tas abîmé, pile débordée.
const ERREURS_GRAVES: [u32; 4] = [0xC000_0005, 0xC000_001D, 0xC000_0374, 0xC000_00FD];
/// Point d'arrêt que Windows pose au démarrage d'un programme surveillé.
const POINT_D_ARRET: u32 = 0x8000_0003;
/// Une erreur répétée à chaque image ne doit remplir ni le disque ni le journal.
const ANALYSES_MAX: usize = 6;
const LIGNES_D_ERREUR_MAX: usize = 500;
/// Au-delà de cette distance de son début, une adresse n'est plus attribuée à un module.
const TAILLE_MODULE_MAX: usize = 1 << 29;

/// Windows exige ce cadrage pour lire les registres.
#[repr(C, align(16))]
struct Registres(CONTEXT);

/// Ce qui est lancé sous surveillance.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Essai {
    Normal,
    Visual,
    Verification,
}

impl Essai {
    fn nom(self) -> &'static str {
        match self {
            Self::Normal => "réglage normal",
            Self::Visual => "réglage « visual »",
            Self::Verification => "vérification, plantage volontaire",
        }
    }
}

pub fn main() {
    let essai = match std::env::args().nth(1).as_deref() {
        Some("planter") => planter(),
        Some("verifier") => Essai::Verification,
        Some("visual") => Essai::Visual,
        _ => Essai::Normal,
    };
    let texte = match surveiller(essai) {
        Ok(bilan) if essai == Essai::Verification && bilan.analyses > 0 => format!(
            "La surveillance fonctionne : {} fichier(s) d'analyse du plantage volontaire dans :\n{}",
            bilan.analyses,
            bilan.dossier.display()
        ),
        Ok(bilan) if bilan.code == 0 => return,
        Ok(bilan) => format!(
            "Visura s'est arrêté anormalement (code 0x{:08X}).\n\n{} fichier(s) d'analyse dans :\n{}\n\n\
             Envoyez ce dossier entier, compressé.",
            bilan.code,
            bilan.analyses,
            bilan.dossier.display()
        ),
        Err(erreur) => format!("La surveillance de Visura n'a pas pu se faire : {erreur}"),
    };
    avertir(&texte);
}

/// Déclenche une exception d'accès mémoire volontaire sans comportement indéfini Rust.
fn planter() -> ! {
    unsafe { RaiseException(0xC000_0005, 0, 0, null()) };
    unreachable!("Windows arrête le programme sur l'exception")
}

struct Bilan {
    code: u32,
    analyses: usize,
    dossier: PathBuf,
}

fn surveiller(essai: Essai) -> io::Result<Bilan> {
    let ici = std::env::current_exe()?;
    let ici = ici.parent().ok_or(io::ErrorKind::NotFound)?;
    let mut surveillance = Surveillance::nouvelle(dossier_des_analyses(ici)?)?;
    surveillance.noter(&format!("Lancement, {}", essai.nom()))?;
    // Gardé jusqu'à la fin : il possède la poignée de Visura.
    let _visura = lancer(ici, essai, &surveillance.dossier)?;
    // Si la surveillance s'arrête, Visura continue.
    if unsafe { DebugSetProcessKillOnExit(0) } == 0 {
        let erreur = io::Error::last_os_error();
        let _ = surveillance.noter(&format!("DebugSetProcessKillOnExit a échoué : {erreur}"));
    }
    surveillance.suivre()
}

/// Crée `analyses/<date>` à côté du programme ou, si Windows y refuse l'écriture (dossier protégé ou en lecture seule), dans
/// `%LOCALAPPDATA%\visura-essai`.
fn dossier_des_analyses(ici: &Path) -> io::Result<PathBuf> {
    let nom = Path::new("analyses").join(horodatage("-", "_", ""));
    let voisin = ici.join(&nom);
    if std::fs::create_dir_all(&voisin).is_ok() {
        return Ok(voisin);
    }
    let local = std::env::var_os("LOCALAPPDATA").ok_or(io::ErrorKind::NotFound)?;
    let repli = Path::new(&local).join("visura-essai").join(nom);
    std::fs::create_dir_all(&repli)?;
    Ok(repli)
}

fn lancer(ici: &Path, essai: Essai, dossier: &Path) -> io::Result<Child> {
    let mut commande = if essai == Essai::Verification {
        let mut outil = Command::new(std::env::current_exe()?);
        outil.arg("planter");
        outil
    } else {
        Command::new(ici.join("visura.exe"))
    };
    commande
        .env("RUST_BACKTRACE", "1")
        // Sans quoi Windows change de gestion de la mémoire pour un programme surveillé, et pourrait masquer le défaut.
        .env("_NO_DEBUG_HEAP", "1")
        .stderr(File::create(dossier.join("messages-visura.txt"))?)
        .creation_flags(DEBUG_ONLY_THIS_PROCESS);
    if essai == Essai::Visual {
        commande.env("WGPU_DX12_PRESENTATION_SYSTEM", "visual");
    }
    commande.spawn()
}

struct Surveillance {
    dossier: PathBuf,
    journal: File,
    processus: HANDLE,
    /// Modules chargés, par adresse de début.
    modules: BTreeMap<usize, String>,
    /// Erreurs déjà analysées (code, adresse, rattrapable).
    analysees: HashSet<(u32, usize, bool)>,
    analyses: usize,
    lignes_d_erreur: usize,
    demarre: bool,
}

impl Surveillance {
    fn nouvelle(dossier: PathBuf) -> io::Result<Self> {
        Ok(Self {
            journal: File::create(dossier.join("journal.txt"))?,
            dossier,
            processus: std::ptr::null_mut(),
            modules: BTreeMap::new(),
            analysees: HashSet::new(),
            analyses: 0,
            lignes_d_erreur: 0,
            demarre: false,
        })
    }

    fn noter(&mut self, texte: &str) -> io::Result<()> {
        writeln!(self.journal, "{}  {texte}", horodatage("-", " ", ":"))
    }

    /// Suit les évènements de Visura jusqu'à sa fin.
    fn suivre(mut self) -> io::Result<Bilan> {
        loop {
            let mut evenement: DEBUG_EVENT = unsafe { zeroed() };
            if unsafe { WaitForDebugEventEx(&mut evenement, INFINITE) } == 0 {
                return Err(io::Error::last_os_error());
            }
            // Une erreur d'écriture du journal ne doit pas figer Visura : la suite de l'évènement d'abord.
            let (suite, fin) = self.traiter(&evenement);
            if unsafe { ContinueDebugEvent(evenement.dwProcessId, evenement.dwThreadId, suite) }
                == 0
            {
                let erreur = io::Error::last_os_error();
                if fin.is_none() {
                    return Err(erreur);
                }
                let _ = self.noter(&format!("ContinueDebugEvent final a échoué : {erreur}"));
            }
            if let Some(code) = fin {
                self.noter(&format!("Fin de Visura, code 0x{code:08X}"))?;
                return Ok(Bilan {
                    code,
                    analyses: self.analyses,
                    dossier: self.dossier,
                });
            }
        }
    }

    /// Traite un évènement ; rend la réponse à faire à Windows et, si Visura est fini, son code.
    fn traiter(&mut self, evenement: &DEBUG_EVENT) -> (NTSTATUS, Option<u32>) {
        // Le champ lu de l'union est celui qu'annonce le code de l'évènement.
        unsafe {
            match evenement.dwDebugEventCode {
                CREATE_PROCESS_DEBUG_EVENT => {
                    let info = evenement.u.CreateProcessInfo;
                    self.processus = info.hProcess;
                    self.retenir_le_module(info.hFile, info.lpBaseOfImage);
                }
                LOAD_DLL_DEBUG_EVENT => {
                    let info = evenement.u.LoadDll;
                    self.retenir_le_module(info.hFile, info.lpBaseOfDll);
                }
                UNLOAD_DLL_DEBUG_EVENT => {
                    let debut = evenement.u.UnloadDll.lpBaseOfDll as usize;
                    self.modules.remove(&debut);
                }
                EXCEPTION_DEBUG_EVENT => {
                    let info = evenement.u.Exception;
                    return (self.erreur(evenement, &info), None);
                }
                EXIT_PROCESS_DEBUG_EVENT => {
                    return (DBG_CONTINUE, Some(evenement.u.ExitProcess.dwExitCode));
                }
                _ => {}
            }
        }
        (DBG_CONTINUE, None)
    }

    fn retenir_le_module(&mut self, fichier: HANDLE, debut: *mut c_void) {
        let nom = chemin_du_fichier(fichier);
        let _ = self.noter(&format!("Module {:#x} {nom}", debut as usize));
        self.modules.insert(debut as usize, nom);
        if !fichier.is_null() {
            unsafe { CloseHandle(fichier) };
        }
    }

    fn erreur(&mut self, evenement: &DEBUG_EVENT, info: &EXCEPTION_DEBUG_INFO) -> NTSTATUS {
        let code = info.ExceptionRecord.ExceptionCode as u32;
        if code == POINT_D_ARRET && !self.demarre {
            self.demarre = true;
            return DBG_CONTINUE;
        }
        let rattrapable = info.dwFirstChance != 0;
        let adresse = info.ExceptionRecord.ExceptionAddress as usize;
        if self.lignes_d_erreur < LIGNES_D_ERREUR_MAX {
            self.lignes_d_erreur += 1;
            let _ = self.noter(&format!(
                "Erreur 0x{code:08X} dans {} (fil {}){}",
                self.lieu(adresse),
                evenement.dwThreadId,
                if rattrapable { "" } else { ", FATALE" }
            ));
        }
        if !rattrapable || ERREURS_GRAVES.contains(&code) {
            self.analyser(evenement, info, (code, adresse, rattrapable));
        }
        DBG_EXCEPTION_NOT_HANDLED
    }

    /// `dxgi.dll+0x4c70f`, comme dans le journal de Windows.
    fn lieu(&self, adresse: usize) -> String {
        match self.modules.range(..=adresse).next_back() {
            Some((debut, chemin)) if adresse - debut < TAILLE_MODULE_MAX => {
                let nom = chemin.rsplit('\\').next().unwrap_or(chemin);
                format!("{nom}+{:#x}", adresse - debut)
            }
            _ => format!("{adresse:#x}"),
        }
    }

    fn analyser(
        &mut self,
        evenement: &DEBUG_EVENT,
        info: &EXCEPTION_DEBUG_INFO,
        erreur: (u32, usize, bool),
    ) {
        // Une place reste réservée à l'erreur fatale.
        let places = if erreur.2 {
            ANALYSES_MAX - 1
        } else {
            ANALYSES_MAX
        };
        if self.analyses >= places || !self.analysees.insert(erreur) {
            return;
        }
        let nom = format!("visura-{}-{:08X}.dmp", self.analyses + 1, erreur.0);
        let resultat = ecrire_l_analyse(&self.dossier.join(&nom), self.processus, evenement, info);
        let _ = match resultat {
            Ok(()) => {
                self.analyses += 1;
                self.noter(&format!("Analyse écrite : {nom}"))
            }
            Err(erreur) => self.noter(&format!("Analyse {nom} impossible : {erreur}")),
        };
    }
}

fn ecrire_l_analyse(
    chemin: &Path,
    processus: HANDLE,
    evenement: &DEBUG_EVENT,
    info: &EXCEPTION_DEBUG_INFO,
) -> io::Result<()> {
    let fichier = File::create(chemin)?;
    let mut registres = registres_du_fil(evenement.dwThreadId)?;
    let mut description = info.ExceptionRecord;
    // Avec `ClientPointers: 0`, le pointeur chaîné désignerait l'espace mémoire du processus surveillé.
    description.ExceptionRecord = std::ptr::null_mut();
    let mut pointeurs = EXCEPTION_POINTERS {
        ExceptionRecord: &mut description,
        ContextRecord: &mut registres.0,
    };
    let exception = MINIDUMP_EXCEPTION_INFORMATION {
        ThreadId: evenement.dwThreadId,
        ExceptionPointers: &mut pointeurs,
        ClientPointers: 0,
    };
    let contenu = MiniDumpWithDataSegs
        | MiniDumpWithHandleData
        | MiniDumpWithUnloadedModules
        | MiniDumpWithIndirectlyReferencedMemory
        | MiniDumpWithThreadInfo
        | MiniDumpIgnoreInaccessibleMemory;
    let ecrit = unsafe {
        MiniDumpWriteDump(
            processus,
            evenement.dwProcessId,
            fichier.as_raw_handle(),
            contenu,
            &exception,
            null(),
            null(),
        )
    };
    if ecrit == 0 {
        let erreur = io::Error::last_os_error();
        drop(fichier);
        let _ = std::fs::remove_file(chemin);
        return Err(erreur);
    }
    Ok(())
}

fn registres_du_fil(fil: u32) -> io::Result<Registres> {
    let mut registres: Registres = unsafe { zeroed() };
    registres.0.ContextFlags = CONTEXT_ALL_AMD64;
    unsafe {
        let poignee = OpenThread(THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION, 0, fil);
        if poignee.is_null() {
            return Err(io::Error::last_os_error());
        }
        let lu = GetThreadContext(poignee, &mut registres.0);
        let erreur = io::Error::last_os_error();
        CloseHandle(poignee);
        if lu == 0 { Err(erreur) } else { Ok(registres) }
    }
}

fn chemin_du_fichier(fichier: HANDLE) -> String {
    let mut tampon = [0u16; 1024];
    let longueur =
        unsafe { GetFinalPathNameByHandleW(fichier, tampon.as_mut_ptr(), tampon.len() as u32, 0) }
            as usize;
    match tampon.get(..longueur) {
        Some(chemin) if longueur > 0 => String::from_utf16_lossy(chemin),
        _ => "(nom inconnu)".to_owned(),
    }
}

/// Date et heure locales, avec ces séparateurs : dans la date, entre la date et l'heure, dans l'heure.
fn horodatage(date: &str, milieu: &str, heure: &str) -> String {
    let mut t: SYSTEMTIME = unsafe { zeroed() };
    unsafe { GetLocalTime(&mut t) };
    format!(
        "{}{date}{:02}{date}{:02}{milieu}{:02}{heure}{:02}{heure}{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

fn avertir(texte: &str) {
    let large = |t: &str| t.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (texte, titre) = (large(texte), large("Visura, version d'essai"));
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            texte.as_ptr(),
            titre.as_ptr(),
            MB_OK | MB_ICONINFORMATION,
        )
    };
}
