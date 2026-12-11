//! A bundle plus every formula compiled once.

use crate::cel::{
    ATTRACTIVENESS_VARS, COUNCIL_SIZE_VARS, DAMAGE_AMOUNT_VARS, DAMAGE_PROBABILITY_VARS,
    DEMAND_VARS, DEPOSIT_APR_VARS, Formula, HINT_WHEN_VARS, INDOOR_WHEN_VARS,
    INSURANCE_PREMIUM_VARS, MOOD_WHEN_VARS, MORTGAGE_APR_VARS, NPC_TENANT_FILL_VARS,
    PLOT_VALUE_PER_M2_VARS, PLOT_VALUE_VARS, PRODUCTIVITY_VARS, QUALITY_VARS,
};
use crate::config::{Bundle, BusinessHint, ConfigError, MoodRule};
use crate::domain::Mood;

/// One mood rule with its predicate compiled.
#[derive(Debug)]
pub struct CompiledMoodRule {
    /// Mood selected when [`Self::when_expr`] is true.
    pub mood: Mood,
    /// Compiled predicate.
    pub when_expr: Formula,
}

/// One business hint with its predicate compiled.
#[derive(Debug)]
pub struct CompiledHint {
    /// i18n key.
    pub key: String,
    /// Compiled predicate.
    pub when_expr: Formula,
}

/// [`Bundle`] plus the formulas services evaluate on the hot path.
#[derive(Debug)]
pub struct CompiledBundle {
    bundle: Bundle,
    plot_value_per_m2: Formula,
    plot_value: Formula,
    productivity: Formula,
    mood_rules: Vec<CompiledMoodRule>,
    demand: Formula,
    attractiveness: Formula,
    quality: Formula,
    hints: Vec<CompiledHint>,
    npc_tenant_fill: Formula,
    mortgage_apr: Formula,
    deposit_apr: Formula,
    damage_probability: Formula,
    damage_amount: Formula,
    insurance_premium: Formula,
    council_size: Formula,
    indoor_when: Formula,
}

impl CompiledBundle {
    /// Checks cross-references and compiles every expression.
    ///
    /// # Errors
    ///
    /// [`ConfigError`] when a cross-reference fails or a formula does not
    /// compile. [`Bundle::validate`](crate::config::Bundle::validate) calls this.
    pub fn compile(bundle: &Bundle) -> Result<Self, ConfigError> {
        bundle.check_refs()?;
        Ok(Self {
            plot_value_per_m2: compile_key(
                "economy.plot_value_per_m2_expr",
                &bundle.economy.plot_value_per_m2_expr,
                PLOT_VALUE_PER_M2_VARS,
            )?,
            plot_value: compile_key(
                "economy.plot_value_expr",
                &bundle.economy.plot_value_expr,
                PLOT_VALUE_VARS,
            )?,
            productivity: compile_key(
                "needs.productivity_expr",
                &bundle.needs.productivity_expr,
                PRODUCTIVITY_VARS,
            )?,
            mood_rules: compile_moods(&bundle.needs.mood_rules)?,
            demand: compile_key(
                "businesses.demand_customers_per_hour_expr",
                &bundle.businesses.demand_customers_per_hour_expr,
                DEMAND_VARS,
            )?,
            attractiveness: compile_key(
                "businesses.attractiveness_expr",
                &bundle.businesses.attractiveness_expr,
                ATTRACTIVENESS_VARS,
            )?,
            quality: compile_key(
                "businesses.quality_expr",
                &bundle.businesses.quality_expr,
                QUALITY_VARS,
            )?,
            hints: compile_hints(&bundle.businesses.hints)?,
            npc_tenant_fill: compile_key(
                "housing.vacancy.npc_tenant_fill_expr",
                &bundle.housing.vacancy.npc_tenant_fill_expr,
                NPC_TENANT_FILL_VARS,
            )?,
            mortgage_apr: compile_key(
                "bank.mortgage.apr_expr",
                &bundle.bank.mortgage.apr_expr,
                MORTGAGE_APR_VARS,
            )?,
            deposit_apr: compile_key(
                "bank.deposit.apr_expr",
                &bundle.bank.deposit.apr_expr,
                DEPOSIT_APR_VARS,
            )?,
            damage_probability: compile_key(
                "hazards.damage_probability_expr",
                &bundle.hazards.damage_probability_expr,
                DAMAGE_PROBABILITY_VARS,
            )?,
            damage_amount: compile_key(
                "hazards.damage_amount_expr",
                &bundle.hazards.damage_amount_expr,
                DAMAGE_AMOUNT_VARS,
            )?,
            insurance_premium: compile_key(
                "hazards.insurance.premium_per_year_expr",
                &bundle.hazards.insurance.premium_per_year_expr,
                INSURANCE_PREMIUM_VARS,
            )?,
            council_size: compile_key(
                "civic.council_size_expr",
                &bundle.civic.council_size_expr,
                COUNCIL_SIZE_VARS,
            )?,
            indoor_when: compile_key(
                "routine.indoor_when_expr",
                &bundle.routine.indoor_when_expr,
                INDOOR_WHEN_VARS,
            )?,
            bundle: bundle.clone(),
        })
    }

    /// The source bundle.
    #[must_use]
    pub const fn bundle(&self) -> &Bundle {
        &self.bundle
    }

    /// Published version, or 0 when the bundle was only loaded from disk.
    #[must_use]
    pub const fn version(&self) -> u64 {
        self.bundle.version
    }

    /// How many expressions were compiled, including mood rules and hints.
    #[must_use]
    pub fn expression_count(&self) -> usize {
        14 + self.mood_rules.len() + self.hints.len()
    }

    /// `economy.plot_value_per_m2_expr`.
    #[must_use]
    pub const fn plot_value_per_m2(&self) -> &Formula {
        &self.plot_value_per_m2
    }

    /// `economy.plot_value_expr`.
    #[must_use]
    pub const fn plot_value(&self) -> &Formula {
        &self.plot_value
    }

    /// `needs.productivity_expr`.
    #[must_use]
    pub const fn productivity(&self) -> &Formula {
        &self.productivity
    }

    /// `needs.mood_rules`, in file order. The first true predicate wins.
    #[must_use]
    pub fn mood_rules(&self) -> &[CompiledMoodRule] {
        &self.mood_rules
    }

    /// `businesses.demand_customers_per_hour_expr`.
    #[must_use]
    pub const fn demand(&self) -> &Formula {
        &self.demand
    }

    /// `businesses.attractiveness_expr`.
    #[must_use]
    pub const fn attractiveness(&self) -> &Formula {
        &self.attractiveness
    }

    /// `businesses.quality_expr`.
    #[must_use]
    pub const fn quality(&self) -> &Formula {
        &self.quality
    }

    /// `businesses.hints`, in file order.
    #[must_use]
    pub fn hints(&self) -> &[CompiledHint] {
        &self.hints
    }

    /// `housing.vacancy.npc_tenant_fill_expr`.
    #[must_use]
    pub const fn npc_tenant_fill(&self) -> &Formula {
        &self.npc_tenant_fill
    }

    /// `bank.mortgage.apr_expr`.
    #[must_use]
    pub const fn mortgage_apr(&self) -> &Formula {
        &self.mortgage_apr
    }

    /// `bank.deposit.apr_expr`.
    #[must_use]
    pub const fn deposit_apr(&self) -> &Formula {
        &self.deposit_apr
    }

    /// `hazards.damage_probability_expr`.
    ///
    /// Skip this when [`crate::config::HazardRadii::damages_buildings`] is
    /// false for the event's kind. A radius of 0 means no building damage.
    #[must_use]
    pub const fn damage_probability(&self) -> &Formula {
        &self.damage_probability
    }

    /// `hazards.damage_amount_expr`.
    #[must_use]
    pub const fn damage_amount(&self) -> &Formula {
        &self.damage_amount
    }

    /// `hazards.insurance.premium_per_year_expr`.
    #[must_use]
    pub const fn insurance_premium(&self) -> &Formula {
        &self.insurance_premium
    }

    /// `civic.council_size_expr`.
    #[must_use]
    pub const fn council_size(&self) -> &Formula {
        &self.council_size
    }

    /// `routine.indoor_when_expr`.
    #[must_use]
    pub const fn indoor_when(&self) -> &Formula {
        &self.indoor_when
    }
}

fn compile_key(key: &str, source: &str, vars: &[&str]) -> Result<Formula, ConfigError> {
    Formula::compile(source, vars).map_err(|err| ConfigError::Invalid(format!("{key}: {err}")))
}

fn compile_moods(rules: &[MoodRule]) -> Result<Vec<CompiledMoodRule>, ConfigError> {
    let mut compiled = Vec::with_capacity(rules.len());
    for (index, rule) in rules.iter().enumerate() {
        compiled.push(CompiledMoodRule {
            mood: rule.mood,
            when_expr: compile_key(
                &format!("needs.mood_rules[{index}].when_expr"),
                &rule.when_expr,
                MOOD_WHEN_VARS,
            )?,
        });
    }
    Ok(compiled)
}

fn compile_hints(hints: &[BusinessHint]) -> Result<Vec<CompiledHint>, ConfigError> {
    let mut compiled = Vec::with_capacity(hints.len());
    for (index, hint) in hints.iter().enumerate() {
        compiled.push(CompiledHint {
            key: hint.key.clone(),
            when_expr: compile_key(
                &format!("businesses.hints[{index}].when_expr"),
                &hint.when_expr,
                HINT_WHEN_VARS,
            )?,
        });
    }
    Ok(compiled)
}
