//! The merged bundle and the JSON published to NATS KV.

use std::fs;
use std::path::Path;

use chrono::{DateTime, Utc};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::BUNDLE_FILES;
use super::bank::BankConfig;
use super::bond::BondConfig;
use super::businesses::BusinessesConfig;
use super::civic::CivicConfig;
use super::economy::EconomyConfig;
use super::error::ConfigError;
use super::features::{FeaturesConfig, PublicFeatures};
use super::hazards::HazardsConfig;
use super::housing::HousingConfig;
use super::names::NamesConfig;
use super::needs::NeedsConfig;
use super::professions::ProfessionsConfig;
use super::routine::RoutineConfig;
use super::rules::RulesConfig;
use super::travel::TravelConfig;

/// One validated config bundle.
///
/// `version` and `effective_at` are assigned by `configctl publish`. A bundle
/// loaded from disk has version 0 and `effective_at` set to the load time.
/// Per-file `version` fields stay inside each section and are informational.
#[derive(Debug, Clone, PartialEq)]
pub struct Bundle {
    /// Published version. Zero until publish.
    pub version: u64,
    /// When services should start using the bundle.
    pub effective_at: DateTime<Utc>,
    /// `economy.yaml`.
    pub economy: EconomyConfig,
    /// `professions.yaml`.
    pub professions: ProfessionsConfig,
    /// `needs.yaml`.
    pub needs: NeedsConfig,
    /// `businesses.yaml`.
    pub businesses: BusinessesConfig,
    /// `housing.yaml`.
    pub housing: HousingConfig,
    /// `bank.yaml`.
    pub bank: BankConfig,
    /// `hazards.yaml`.
    pub hazards: HazardsConfig,
    /// `travel.yaml`.
    pub travel: TravelConfig,
    /// `bond.yaml`.
    pub bond: BondConfig,
    /// `civic.yaml`.
    pub civic: CivicConfig,
    /// `routine.yaml`.
    pub routine: RoutineConfig,
    /// `names.yaml`.
    pub names: NamesConfig,
    /// `features.yaml`.
    pub features: FeaturesConfig,
    /// `rules.yaml`.
    pub rules: RulesConfig,
}

/// The subset served by `GET /config/public`: everything except rate limits.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PublicBundle {
    /// Published version.
    pub version: u64,
    /// When the bundle became effective.
    pub effective_at: DateTime<Utc>,
    /// Economy rules.
    pub economy: EconomyConfig,
    /// Professions.
    pub professions: ProfessionsConfig,
    /// Needs model.
    pub needs: NeedsConfig,
    /// Business categories and formulas.
    pub businesses: BusinessesConfig,
    /// Housing rules.
    pub housing: HousingConfig,
    /// Bank rules.
    pub bank: BankConfig,
    /// Hazard model.
    pub hazards: HazardsConfig,
    /// Travel modes.
    pub travel: TravelConfig,
    /// Bond rules.
    pub bond: BondConfig,
    /// Civic rules.
    pub civic: CivicConfig,
    /// Daily routine.
    pub routine: RoutineConfig,
    /// Name builder.
    pub names: NamesConfig,
    /// Flags, simulation bounds, and auth limits. No rate limits.
    pub features: PublicFeatures,
    /// World rules.
    pub rules: RulesConfig,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BundleFiles {
    economy: EconomyConfig,
    professions: ProfessionsConfig,
    needs: NeedsConfig,
    businesses: BusinessesConfig,
    housing: HousingConfig,
    bank: BankConfig,
    hazards: HazardsConfig,
    travel: TravelConfig,
    bond: BondConfig,
    civic: CivicConfig,
    routine: RoutineConfig,
    names: NamesConfig,
    features: FeaturesConfig,
    rules: RulesConfig,
}

#[derive(Debug, Serialize, Deserialize)]
struct KvEnvelope {
    version: u64,
    effective_at: DateTime<Utc>,
    bundle: BundleFiles,
}

impl Bundle {
    /// Loads `dir/<file>.yaml` for every file in the config contract.
    ///
    /// # Errors
    ///
    /// [`ConfigError`] when a file is missing or does not match its type.
    /// Unknown keys are rejected.
    pub fn load_dir(dir: impl AsRef<Path>) -> Result<Self, ConfigError> {
        let dir = dir.as_ref();
        let files = BundleFiles {
            economy: read_yaml(&dir.join("economy.yaml"))?,
            professions: read_yaml(&dir.join("professions.yaml"))?,
            needs: read_yaml(&dir.join("needs.yaml"))?,
            businesses: read_yaml(&dir.join("businesses.yaml"))?,
            housing: read_yaml(&dir.join("housing.yaml"))?,
            bank: read_yaml(&dir.join("bank.yaml"))?,
            hazards: read_yaml(&dir.join("hazards.yaml"))?,
            travel: read_yaml(&dir.join("travel.yaml"))?,
            bond: read_yaml(&dir.join("bond.yaml"))?,
            civic: read_yaml(&dir.join("civic.yaml"))?,
            routine: read_yaml(&dir.join("routine.yaml"))?,
            names: read_yaml(&dir.join("names.yaml"))?,
            features: read_yaml(&dir.join("features.yaml"))?,
            rules: read_yaml(&dir.join("rules.yaml"))?,
        };
        Ok(Self::from_files(files, 0, Utc::now()))
    }

    /// Cross-references and formula compilation.
    ///
    /// Accepts the workplace kind `office` and a hazard radius of 0.
    ///
    /// # Errors
    ///
    /// [`ConfigError`] when a reference is dangling or an expression does
    /// not compile against its variable set.
    pub fn validate(&self) -> Result<(), ConfigError> {
        crate::cel::CompiledBundle::compile(self).map(|_| ())
    }

    /// Replaces the publication version and effective time.
    pub fn set_publication(&mut self, version: u64, effective_at: DateTime<Utc>) {
        self.version = version;
        self.effective_at = effective_at;
    }

    /// Pretty JSON of the merged files, without the KV envelope.
    ///
    /// # Errors
    ///
    /// [`ConfigError::Json`] if serialization fails.
    pub fn to_merged_pretty(&self) -> Result<String, ConfigError> {
        serde_json::to_string_pretty(&self.files())
            .map_err(|err| ConfigError::Json(err.to_string()))
    }

    /// The KV document `{"version","effective_at","bundle"}`.
    ///
    /// # Errors
    ///
    /// [`ConfigError::Json`] if serialization fails.
    pub fn to_kv_vec(&self) -> Result<Vec<u8>, ConfigError> {
        let envelope = KvEnvelope {
            version: self.version,
            effective_at: self.effective_at,
            bundle: self.files(),
        };
        serde_json::to_vec(&envelope).map_err(|err| ConfigError::Json(err.to_string()))
    }

    /// Parses a KV document.
    ///
    /// # Errors
    ///
    /// [`ConfigError::Json`] when the bytes are not the envelope.
    pub fn from_kv_slice(bytes: &[u8]) -> Result<Self, ConfigError> {
        let envelope: KvEnvelope =
            serde_json::from_slice(bytes).map_err(|err| ConfigError::Json(err.to_string()))?;
        Ok(Self::from_files(
            envelope.bundle,
            envelope.version,
            envelope.effective_at,
        ))
    }

    /// Everything except `features.rate_limits`.
    #[must_use]
    pub fn public_view(&self) -> PublicBundle {
        PublicBundle {
            version: self.version,
            effective_at: self.effective_at,
            economy: self.economy.clone(),
            professions: self.professions.clone(),
            needs: self.needs.clone(),
            businesses: self.businesses.clone(),
            housing: self.housing.clone(),
            bank: self.bank.clone(),
            hazards: self.hazards.clone(),
            travel: self.travel.clone(),
            bond: self.bond.clone(),
            civic: self.civic.clone(),
            routine: self.routine.clone(),
            names: self.names.clone(),
            features: self.features.public_view(),
            rules: self.rules,
        }
    }

    /// File stems this loader expects, in a stable order.
    #[must_use]
    pub const fn file_stems() -> &'static [&'static str] {
        BUNDLE_FILES
    }

    fn files(&self) -> BundleFiles {
        BundleFiles {
            economy: self.economy.clone(),
            professions: self.professions.clone(),
            needs: self.needs.clone(),
            businesses: self.businesses.clone(),
            housing: self.housing.clone(),
            bank: self.bank.clone(),
            hazards: self.hazards.clone(),
            travel: self.travel.clone(),
            bond: self.bond.clone(),
            civic: self.civic.clone(),
            routine: self.routine.clone(),
            names: self.names.clone(),
            features: self.features.clone(),
            rules: self.rules,
        }
    }

    fn from_files(files: BundleFiles, version: u64, effective_at: DateTime<Utc>) -> Self {
        Self {
            version,
            effective_at,
            economy: files.economy,
            professions: files.professions,
            needs: files.needs,
            businesses: files.businesses,
            housing: files.housing,
            bank: files.bank,
            hazards: files.hazards,
            travel: files.travel,
            bond: files.bond,
            civic: files.civic,
            routine: files.routine,
            names: files.names,
            features: files.features,
            rules: files.rules,
        }
    }
}

fn read_yaml<T: DeserializeOwned>(path: &Path) -> Result<T, ConfigError> {
    let text = fs::read_to_string(path).map_err(|source| ConfigError::Read {
        path: path.display().to_string(),
        source,
    })?;
    serde_yaml::from_str(&text).map_err(|source| ConfigError::Parse {
        path: path.display().to_string(),
        source,
    })
}
