// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Date et heure de France métropolitaine, sans dépendance : l'heure d'été européenne suit une règle fixe.

use std::time::{SystemTime, UNIX_EPOCH};

const HEURE_S: u64 = 3_600;
const JOUR_S: u64 = 86_400;

/// Date et heure civiles : année, mois, jour, heure, minute, seconde.
pub type DateHeure = [u32; 6];

/// Instant présent à l'heure de France métropolitaine.
pub fn maintenant() -> DateHeure {
    let secondes = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duree| duree.as_secs());
    heure_de_france(secondes)
}

/// Date et heure de France métropolitaine, `secondes` après le 1er janvier 1970 UTC.
fn heure_de_france(secondes: u64) -> DateHeure {
    let decalage = if est_heure_d_ete(secondes) { 2 } else { 1 };
    date_heure_utc(secondes + decalage * HEURE_S)
}

/// Heure d'été : du dernier dimanche de mars au dernier dimanche d'octobre, à 1 h UTC.
fn est_heure_d_ete(secondes: u64) -> bool {
    let [_, mois, jour, heure, ..] = date_heure_utc(secondes);
    // Le 1er janvier 1970 était un jeudi : 0 = dimanche.
    let jour_de_semaine = ((secondes / JOUR_S + 4) % 7) as u32;
    // Mars et octobre ont 31 jours : le dernier dimanche est passé si aucun dimanche ne reste dans le mois.
    let dernier_dimanche_passe = if jour_de_semaine == 0 {
        jour >= 25 && heure >= 1
    } else {
        jour + (7 - jour_de_semaine) > 31
    };
    match mois {
        4..=9 => true,
        3 => dernier_dimanche_passe,
        10 => !dernier_dimanche_passe,
        _ => false,
    }
}

/// Date civile (calendrier grégorien) de `secondes` depuis le 1er janvier 1970 UTC.
pub fn date_heure_utc(secondes: u64) -> DateHeure {
    let jours = (secondes / 86_400) as i64;
    let dans_le_jour = (secondes % 86_400) as u32;
    // Jours depuis le 1er mars 0000, par cycles de 400 ans (146 097 jours).
    let z = jours + 719_468;
    let cycle = z.div_euclid(146_097);
    let jour_du_cycle = z.rem_euclid(146_097);
    let annee_du_cycle = (jour_du_cycle - jour_du_cycle / 1_460 + jour_du_cycle / 36_524
        - jour_du_cycle / 146_096)
        / 365;
    let jour_de_l_annee =
        jour_du_cycle - (365 * annee_du_cycle + annee_du_cycle / 4 - annee_du_cycle / 100);
    let mois_decale = (5 * jour_de_l_annee + 2) / 153;
    let jour = (jour_de_l_annee - (153 * mois_decale + 2) / 5 + 1) as u32;
    let mois = if mois_decale < 10 {
        mois_decale + 3
    } else {
        mois_decale - 9
    } as u32;
    let annee = (annee_du_cycle + cycle * 400 + i64::from(mois <= 2)) as u32;
    [
        annee,
        mois,
        jour,
        dans_le_jour / 3_600,
        dans_le_jour % 3_600 / 60,
        dans_le_jour % 60,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_date_civile_est_celle_du_calendrier_gregorien() {
        assert_eq!(date_heure_utc(0), [1970, 1, 1, 0, 0, 0]);
        // 29 février 2024, 23 h 59 min 59 s (année bissextile).
        assert_eq!(date_heure_utc(1_709_251_199), [2024, 2, 29, 23, 59, 59]);
        // 18 décembre 2026, 13 h 05 min 09 s.
        assert_eq!(date_heure_utc(1_797_599_109), [2026, 12, 18, 13, 5, 9]);
        // 1er mars 2100 : 2100 n'est pas bissextile.
        assert_eq!(date_heure_utc(4_107_542_400), [2100, 3, 1, 0, 0, 0]);
    }

    #[test]
    fn l_heure_de_france_suit_l_heure_d_ete() {
        for (secondes, attendu) in [
            // Dimanche 29 mars 2026 : 0 h 59 puis 1 h UTC.
            (1_774_745_940, [2026, 3, 29, 1, 59, 0]),
            (1_774_746_000, [2026, 3, 29, 3, 0, 0]),
            // Dimanche 25 octobre 2026 : 0 h 59 puis 1 h UTC.
            (1_792_889_940, [2026, 10, 25, 2, 59, 0]),
            (1_792_890_000, [2026, 10, 25, 2, 0, 0]),
            // En été, 22 h 30 UTC est déjà le lendemain.
            (1_783_031_400, [2026, 7, 3, 0, 30, 0]),
            // Lundi 30 mars et samedi 24 octobre 2026.
            (1_774_828_800, [2026, 3, 30, 2, 0, 0]),
            (1_792_800_000, [2026, 10, 24, 2, 0, 0]),
        ] {
            assert_eq!(heure_de_france(secondes), attendu, "{secondes}");
        }
    }
}
