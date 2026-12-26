//! Catálogo de modelos guardados: índice JSON + ficheros en data_dir/models.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Entrada del catálogo: metadatos de un modelo guardado.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub id: String,
    pub name: String,
    pub description: String,
    pub tags: Vec<String>,
    /// Ficheros guardados (nombres relativos a models/), p. ej. ["m.glb","m.stl"].
    pub files: Vec<String>,
    pub created: String,
}

/// Índice completo del catálogo.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Catalog {
    pub entries: Vec<CatalogEntry>,
}

impl Catalog {
    fn index_path() -> PathBuf {
        crate::settings::Settings::data_dir().join("catalog.json")
    }

    pub fn models_dir() -> PathBuf {
        crate::settings::Settings::data_dir().join("models")
    }

    /// Carga el índice; si falta o está corrupto, catálogo vacío.
    pub fn load() -> Self {
        std::fs::read_to_string(Self::index_path())
            .ok()
            .and_then(|s| serde_json::from_str::<Catalog>(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::index_path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self).expect("Catalog serializable"))?;
        std::fs::rename(&tmp, path)
    }

    /// Añade una entrada (con id único) y persiste. Devuelve la entrada.
    pub fn add(&mut self, name: &str, description: &str, tags: Vec<String>, files: Vec<String>) -> CatalogEntry {
        let id = format!(
            "{}-{}",
            name.to_lowercase().replace(' ', "-"),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        );
        let entry = CatalogEntry {
            id,
            name: name.into(),
            description: description.into(),
            tags,
            files,
            created: chrono_now(),
        };
        self.entries.push(entry.clone());
        let _ = self.save();
        entry
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id);
        if self.entries.len() == before {
            false
        } else {
            let _ = self.save();
            true
        }
    }

    /// Ruta absoluta de un fichero del catálogo.
    pub fn file_path(_entry: &CatalogEntry, file: &str) -> PathBuf {
        Self::models_dir().join(file)
    }
}

fn chrono_now() -> String {
    // Fecha ISO-8601 sin dependencias extra: usamos la unix epoch formateada a mano.
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (y, mo, d) = days_to_ymd(secs / 86400);
    format!("{y:04}-{mo:02}-{d:02}")
}

/// Conversión días desde epoch → (año, mes, día) — algoritmo civil de Howard Hinnant.
fn days_to_ymd(z: u64) -> (u64, u64, u64) {
    let z = z + 719468;
    let era = z / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_conversion() {
        // 2026-12-26 = 20813 días desde epoch (verificación independiente).
        assert_eq!(days_to_ymd(20813), (2026, 12, 26));
        assert_eq!(days_to_ymd(0), (1970, 1, 1));
    }

    #[test]
    fn catalog_roundtrip_json() {
        let mut c = Catalog::default();
        c.entries.push(CatalogEntry {
            id: "a".into(),
            name: "torre".into(),
            description: "demo".into(),
            tags: vec!["test".into()],
            files: vec!["torre.glb".into()],
            created: "2026-12-26".into(),
        });
        let json = serde_json::to_string(&c).unwrap();
        let back: Catalog = serde_json::from_str(&json).unwrap();
        assert_eq!(back.entries.len(), 1);
        assert_eq!(back.entries[0].name, "torre");
    }
}