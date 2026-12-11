//! Typed config bundle.
//!
//! YAML files in `config/` merge into [`Bundle`]. Unknown keys are rejected.
//! Amounts in the files are coins; call the `*_coins` methods for centi-coins.

mod bank;
mod bond;
mod bundle;
mod businesses;
mod civic;
mod common;
mod economy;
mod error;
mod features;
mod hazards;
mod housing;
mod names;
mod needs;
mod professions;
mod routine;
mod rules;
mod schema;
mod travel;
mod validate;

pub use bank::{BankConfig, DepositRules, MortgageRules};
pub use bond::{
    BondConfig, ChoiceBoost, ChoiceRules, FamiliarityThresholds, Friendship, Passport,
    RegularPerks, SystemMessage, WageBudget,
};
pub use bundle::{Bundle, PublicBundle};
pub use businesses::{
    BusinessHint, BusinessesConfig, Categories, Category, CategoryShares, NeedRestore, NpcFiller,
    OpeningWindows, PriceLevels, WeatherMult,
};
pub use civic::{
    BudgetLever, CivicConfig, ElectionRules, InactivityLever, Levers, MinMax, ProposalRules,
    ZoningLever,
};
pub use common::{HourWindow, MonthDay};
pub use economy::{
    AuctionRules, Bankruptcy, DefaultTaxes, EconomyConfig, KindMult, NpcMarket, NpcOwnerShares,
    Upgrade,
};
pub use error::ConfigError;
pub use features::{
    AuthLimits, FeatureFlags, FeaturedCity, FeaturesConfig, PublicFeatures, RateLimits, SimBounds,
};
pub use hazards::{HazardRadii, HazardsConfig, Insurance};
pub use housing::{HomelessRules, HousingConfig, Vacancy};
pub use names::{NamePattern, NamesConfig};
pub use needs::{MoodRule, NeedPoints, NeedsConfig, RestByHousing, SleepRules, SoupKitchen};
pub use professions::{
    EducationTier, Profession, ProfessionsConfig, SeniorityBand, SeniorityTable, TrainingCost,
    WorkHours,
};
pub use routine::{HobbyPlaces, RoutineBlock, RoutineConfig};
pub use rules::RulesConfig;
pub use schema::check_dir as check_schemas;
pub use travel::{TravelConfig, TravelModeCfg, TravelModes};

/// File stems merged into a bundle, in load order.
pub const BUNDLE_FILES: &[&str] = &[
    "economy",
    "professions",
    "needs",
    "businesses",
    "housing",
    "bank",
    "hazards",
    "travel",
    "bond",
    "civic",
    "routine",
    "names",
    "features",
    "rules",
];
