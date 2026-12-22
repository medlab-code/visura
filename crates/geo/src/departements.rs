// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Départements proposés et leurs métropoles. Source : IGN ADMINEXPRESS-COG-CARTO-PE.LATEST, couches `departement` et
//! `epci` de nature « Métropole » (22/12/2026).
//!
//! France continentale seulement : la grille d'altitude RAF20 ne couvre ni la Corse ni l'outre-mer.

use crate::geodesie::EmpriseWgs84;

#[derive(Debug, PartialEq)]
pub struct Departement {
    /// Code INSEE.
    pub code: &'static str,
    pub nom: &'static str,
    pub emprise: EmpriseWgs84,
}

#[derive(Debug, PartialEq)]
pub struct Metropole {
    pub siren: &'static str,
    pub nom: &'static str,
    /// Codes INSEE des départements où elle a des communes.
    pub departements: &'static [&'static str],
}

impl Departement {
    pub fn trouver(code: &str) -> Option<&'static Self> {
        DEPARTEMENTS.iter().find(|d| d.code == code)
    }

    /// La Côte-d'Or, département par défaut.
    pub fn cote_dor() -> &'static Self {
        Self::trouver("21").expect("la Côte-d'Or est dans la table")
    }

    /// Métropoles qui ont des communes dans le département.
    pub fn metropoles(&self) -> impl Iterator<Item = &'static Metropole> {
        let code = self.code;
        METROPOLES
            .iter()
            .filter(move |m| m.departements.contains(&code))
    }
}

/// `emprise` : longitude et latitude minimales, puis maximales.
const fn dep(code: &'static str, nom: &'static str, emprise: [f64; 4]) -> Departement {
    let [lon_min, lat_min, lon_max, lat_max] = emprise;
    Departement {
        code,
        nom,
        emprise: EmpriseWgs84 {
            lon_min,
            lat_min,
            lon_max,
            lat_max,
        },
    }
}

const fn met(
    siren: &'static str,
    nom: &'static str,
    departements: &'static [&'static str],
) -> Metropole {
    Metropole {
        siren,
        nom,
        departements,
    }
}

/// Départements, par code.
pub static DEPARTEMENTS: [Departement; 94] = [
    dep("01", "Ain", [4.7281, 45.6112, 6.1701, 46.5192]),
    dep("02", "Aisne", [2.958, 48.8374, 4.2559, 50.0695]),
    dep("03", "Allier", [2.2787, 45.9307, 4.0047, 46.8043]),
    dep(
        "04",
        "Alpes-de-Haute-Provence",
        [5.4979, 43.6683, 6.9634, 44.66],
    ),
    dep("05", "Hautes-Alpes", [5.4183, 44.1864, 7.0772, 45.1269]),
    dep("06", "Alpes-Maritimes", [6.6359, 43.4803, 7.7162, 44.3613]),
    dep("07", "Ardèche", [3.8621, 44.2643, 4.8864, 45.3662]),
    dep("08", "Ardennes", [4.0252, 49.2269, 5.3943, 50.1682]),
    dep("09", "Ariège", [0.8261, 42.5715, 2.1759, 43.3163]),
    dep("10", "Aube", [3.3842, 47.9236, 4.8634, 48.7168]),
    dep("11", "Aude", [1.6884, 42.6489, 3.2402, 43.4601]),
    dep("12", "Aveyron", [1.8395, 43.6906, 3.4518, 44.9415]),
    dep("13", "Bouches-du-Rhône", [4.2302, 43.1602, 5.8135, 43.9242]),
    dep("14", "Calvados", [-1.1598, 48.7516, 0.4464, 49.43]),
    dep("15", "Cantal", [2.0628, 44.6157, 3.3715, 45.4822]),
    dep("16", "Charente", [-0.4632, 45.1916, 0.9427, 46.1394]),
    dep(
        "17",
        "Charente-Maritime",
        [-1.5625, 45.089, 0.0059, 46.3708],
    ),
    dep("18", "Cher", [1.7736, 46.4204, 3.0794, 47.6292]),
    dep("19", "Corrèze", [1.2264, 44.9202, 2.5287, 45.764]),
    dep("21", "Côte-d'Or", [4.0651, 46.8998, 5.5184, 48.0313]),
    dep("22", "Côtes-d'Armor", [-3.6646, 48.0325, -1.909, 48.8691]),
    dep("23", "Creuse", [1.3725, 45.6641, 2.6113, 46.4553]),
    dep("24", "Dordogne", [-0.0419, 44.5713, 1.4483, 45.7148]),
    dep("25", "Doubs", [5.6987, 46.5537, 7.0624, 47.5797]),
    dep("26", "Drôme", [4.6476, 44.1154, 5.8304, 45.344]),
    dep("27", "Eure", [0.2968, 48.6666, 1.8029, 49.4853]),
    dep("28", "Eure-et-Loir", [0.7556, 47.9538, 1.9943, 48.9411]),
    dep("29", "Finistère", [-5.1413, 47.7645, -3.3868, 48.7528]),
    dep("30", "Gard", [3.2627, 43.4605, 4.8456, 44.4597]),
    dep("31", "Haute-Garonne", [0.4416, 42.6899, 2.0484, 43.9207]),
    dep("32", "Gers", [-0.2822, 43.3108, 1.2011, 44.0781]),
    dep("33", "Gironde", [-1.2609, 44.1938, 0.3152, 45.5726]),
    dep("34", "Hérault", [2.5395, 43.2102, 4.1946, 43.969]),
    dep(
        "35",
        "Ille-et-Vilaine",
        [-2.2878, 47.6316, -1.0168, 48.7031],
    ),
    dep("36", "Indre", [0.8674, 46.3469, 2.2046, 47.277]),
    dep("37", "Indre-et-Loire", [0.0535, 46.7367, 1.365, 47.7096]),
    dep("38", "Isère", [4.742, 44.696, 6.3589, 45.8833]),
    dep("39", "Jura", [5.252, 46.2606, 6.2072, 47.306]),
    dep("40", "Landes", [-1.5301, 43.4908, 0.1368, 44.5324]),
    dep("41", "Loir-et-Cher", [0.5804, 47.1863, 2.2479, 48.1332]),
    dep("42", "Loire", [3.6901, 45.2316, 4.7601, 46.2766]),
    dep("43", "Haute-Loire", [3.0822, 44.7439, 4.4876, 45.4277]),
    dep("44", "Loire-Atlantique", [-2.5588, 46.86, -0.9466, 47.8344]),
    dep("45", "Loiret", [1.5123, 47.4832, 3.1285, 48.345]),
    dep("46", "Lot", [0.9815, 44.2033, 2.2107, 45.0456]),
    dep("47", "Lot-et-Garonne", [-0.1407, 43.9736, 1.0781, 44.7646]),
    dep("48", "Lozère", [2.9816, 44.1144, 3.9984, 44.9758]),
    dep("49", "Maine-et-Loire", [-1.3542, 46.9688, 0.2345, 47.8099]),
    dep("50", "Manche", [-1.9473, 48.4567, -0.7366, 49.7266]),
    dep("51", "Marne", [3.3959, 48.5152, 5.0391, 49.4079]),
    dep("52", "Haute-Marne", [4.6266, 47.5765, 5.8907, 48.6889]),
    dep("53", "Mayenne", [-1.2388, 47.7333, -0.0498, 48.568]),
    dep("54", "Meurthe-et-Moselle", [5.4261, 48.35, 7.1232, 49.5634]),
    dep("55", "Meuse", [4.8888, 48.4108, 5.8541, 49.6168]),
    dep("56", "Morbihan", [-3.7334, 47.2785, -2.0353, 48.2109]),
    dep("57", "Moselle", [5.8934, 48.5273, 7.6401, 49.5121]),
    dep("58", "Nièvre", [2.8448, 46.651, 4.2309, 47.5882]),
    dep("59", "Nord", [2.0893, 49.9708, 4.2313, 51.0892]),
    dep("60", "Oise", [1.6889, 49.0605, 3.1656, 49.7587]),
    dep("61", "Orne", [-0.8603, 48.1823, 0.9765, 48.9726]),
    dep("62", "Pas-de-Calais", [1.5554, 50.0198, 3.1883, 51.0067]),
    dep("63", "Puy-de-Dôme", [2.388, 45.287, 3.9854, 46.2566]),
    dep(
        "64",
        "Pyrénées-Atlantiques",
        [-1.7924, 42.7788, 0.0298, 43.5969],
    ),
    dep("65", "Hautes-Pyrénées", [-0.3269, 42.6757, 0.6462, 43.6076]),
    dep(
        "66",
        "Pyrénées-Orientales",
        [1.7237, 42.3329, 3.1758, 42.9186],
    ),
    dep("67", "Bas-Rhin", [6.9445, 48.1203, 8.2325, 49.0779]),
    dep("68", "Haut-Rhin", [6.8415, 47.421, 7.6219, 48.3109]),
    dep("69", "Rhône", [4.2438, 45.4541, 5.1594, 46.3028]),
    dep("70", "Haute-Saône", [5.3723, 47.255, 6.8237, 48.0242]),
    dep("71", "Saône-et-Loire", [3.6225, 46.156, 5.4631, 47.1558]),
    dep("72", "Sarthe", [-0.4481, 47.5684, 0.9167, 48.4851]),
    dep("73", "Savoie", [5.6219, 45.0517, 7.1832, 45.9383]),
    dep("74", "Haute-Savoie", [5.8054, 45.6838, 7.0445, 46.4081]),
    dep("75", "Paris", [2.2242, 48.8156, 2.4699, 48.9021]),
    dep("76", "Seine-Maritime", [0.0656, 49.2513, 1.7891, 50.0714]),
    dep("77", "Seine-et-Marne", [2.3923, 48.12, 3.5556, 49.1178]),
    dep("78", "Yvelines", [1.4472, 48.4388, 2.2267, 49.085]),
    dep("79", "Deux-Sèvres", [-0.9036, 45.9696, 0.2204, 47.1085]),
    dep("80", "Somme", [1.3805, 49.5717, 3.2028, 50.3676]),
    dep("81", "Tarn", [1.5351, 43.3822, 2.9375, 44.2007]),
    dep("82", "Tarn-et-Garonne", [0.7383, 43.7713, 1.9902, 44.394]),
    dep("83", "Var", [5.6559, 42.9821, 6.9335, 43.8089]),
    dep("84", "Vaucluse", [4.6492, 43.6587, 5.7574, 44.4235]),
    dep("85", "Vendée", [-2.3996, 46.2676, -0.5381, 47.0838]),
    dep("86", "Vienne", [-0.1051, 46.0483, 1.2133, 47.176]),
    dep("87", "Haute-Vienne", [0.6292, 45.4366, 1.9104, 46.4016]),
    dep("88", "Vosges", [5.3936, 47.8132, 7.1984, 48.5137]),
    dep("89", "Yonne", [2.8485, 47.3112, 4.3404, 48.3987]),
    dep(
        "90",
        "Territoire de Belfort",
        [6.7579, 47.4333, 7.1434, 47.8251],
    ),
    dep("91", "Essonne", [1.915, 48.2857, 2.5857, 48.7762]),
    dep("92", "Hauts-de-Seine", [2.1458, 48.7293, 2.3369, 48.9511]),
    dep(
        "93",
        "Seine-Saint-Denis",
        [2.2883, 48.8072, 2.6028, 49.0124],
    ),
    dep("94", "Val-de-Marne", [2.3086, 48.6884, 2.6149, 48.8615]),
    dep("95", "Val-d'Oise", [1.6087, 48.9086, 2.5951, 49.2385]),
];

/// Métropoles, par numéro SIREN.
pub static METROPOLES: [Metropole; 22] = [
    met("200023414", "Métropole Rouen Normandie", &["76"]),
    met("200030195", "Métropole Nice Côte d'Azur", &["06"]),
    met("200039865", "Euro-métropole de Metz", &["57"]),
    met("200040715", "Grenoble-Alpes-Métropole", &["38"]),
    met("200046977", "Métropole de Lyon", &["69"]),
    met(
        "200054781",
        "Métropole du Grand Paris",
        &["75", "91", "92", "93", "94", "95"],
    ),
    met(
        "200054807",
        "Métropole d'Aix-Marseille-Provence",
        &["13", "83", "84"],
    ),
    met("200093201", "Métropole Européenne de Lille", &["59"]),
    met("242100410", "Dijon Métropole", &["21"]),
    met("242900314", "Brest Métropole", &["29"]),
    met("243100518", "Toulouse Métropole", &["31"]),
    met("243300316", "Bordeaux Métropole", &["33"]),
    met("243400017", "Montpellier Méditerranée Métropole", &["34"]),
    met("243500139", "Rennes Métropole", &["35"]),
    met("243700754", "Tours Métropole Val de Loire", &["37"]),
    met("244200770", "Saint-Etienne Métropole", &["42"]),
    met("244400404", "Nantes Métropole", &["44"]),
    met("244500468", "Orléans Métropole", &["45"]),
    met("245400676", "Métropole du Grand Nancy", &["54"]),
    met("246300701", "Clermont Auvergne Métropole", &["63"]),
    met("246700488", "Eurométropole de Strasbourg", &["67"]),
    met(
        "248300543",
        "Métropole Toulon-Provence-Méditerranée",
        &["83"],
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::territoire::{EMPRISE_COTE_DOR, EMPRISE_COTE_DOR_50KM};

    #[test]
    fn la_cote_d_or_garde_son_emprise_et_sa_marge() {
        let proches = |a: EmpriseWgs84, b: EmpriseWgs84, tolerance: f64| {
            [
                a.lon_min - b.lon_min,
                a.lat_min - b.lat_min,
                a.lon_max - b.lon_max,
                a.lat_max - b.lat_max,
            ]
            .iter()
            .all(|ecart| ecart.abs() < tolerance)
        };
        let emprise = Departement::cote_dor().emprise;
        assert!(proches(emprise, EMPRISE_COTE_DOR, 2e-4));
        // La marge figée est arrondie au centième de degré.
        assert!(proches(emprise.elargie(50.0), EMPRISE_COTE_DOR_50KM, 0.01));
    }

    #[test]
    fn les_codes_sont_uniques_et_les_metropoles_rattachees() {
        assert!(DEPARTEMENTS.windows(2).all(|d| d[0].code < d[1].code));
        for metropole in &METROPOLES {
            for code in metropole.departements {
                assert!(Departement::trouver(code).is_some(), "{}", metropole.nom);
            }
        }
        let noms = |code| -> Vec<&str> {
            let departement = Departement::trouver(code).expect("département");
            departement.metropoles().map(|m| m.nom).collect()
        };
        assert_eq!(noms("21"), ["Dijon Métropole"]);
        assert_eq!(noms("71"), [""; 0]);
        assert_eq!(noms("83").len(), 2);
    }
}
