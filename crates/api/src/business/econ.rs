//! Rules evaluated from the compiled config bundle.
//!
//! `terra_core::economy` is still the T04 stub (`sim` only), so quality,
//! hints, and mood run the bundle formulas `economy::business::quality`,
//! `economy::business::hint`, and `economy::needs::mood` are specified to
//! wrap. Travel, capacity, wages, and familiarity follow the same config
//! keys those modules document. When the economy functions land, this is
//! the file that should call them.

use terra_core::cel::{CompiledBundle, Ctx};
use terra_core::config::{EducationTier, Profession};
use terra_core::domain::{
    BusinessCategory, CivicKind, Coins, Familiarity, Housing, Mood, Needs, Seniority,
};
use terra_core::reality::RealitySnapshot;

use super::fail;
use super::rules::{self, TravelOffer};

/// Borrowed view of the active bundle.
pub(crate) struct Econ<'a> {
    compiled: &'a CompiledBundle,
}

impl<'a> Econ<'a> {
    /// Reads formulas and keys from `compiled`.
    #[must_use]
    pub(crate) fn new(compiled: &'a CompiledBundle) -> Self {
        Self { compiled }
    }

    fn bundle(&self) -> &terra_core::config::Bundle {
        self.compiled.bundle()
    }

    /// Whether a homeless avatar may open a business.
    #[must_use]
    pub(crate) fn homeless_can_run_business(&self) -> bool {
        self.bundle().housing.homeless.can_run_business
    }

    /// Hourly customer capacity of a footprint.
    #[must_use]
    pub(crate) fn customer_capacity(&self, area_m2: f64, category: BusinessCategory) -> f64 {
        let per = self
            .bundle()
            .businesses
            .categories
            .get(category.as_str())
            .map_or(0.0, |item| item.capacity_per_m2_per_hour);
        rules::customer_capacity(area_m2, per)
    }

    /// Staff cap from capacity and `staff_cap_per_m2`.
    #[must_use]
    pub(crate) fn staff_cap(&self, area_m2: f64, category: BusinessCategory) -> i32 {
        let customers = self.customer_capacity(area_m2, category);
        rules::staff_cap(customers, self.bundle().businesses.staff_cap_per_m2)
    }

    /// `businesses.quality_expr`.
    pub(crate) fn quality(
        &self,
        staff: f64,
        capacity: f64,
        condition: f64,
    ) -> Result<f64, crate::error::ApiError> {
        let ctx = Ctx::new()
            .obj("business", |business| {
                business.num("staff", staff).num("capacity", capacity)
            })
            .obj("plot", |plot| plot.num("condition", condition));
        self.compiled
            .quality()
            .eval_f64(&ctx)
            .map_err(fail::internal)
    }

    /// First matching `businesses.hints` entry.
    pub(crate) fn hint(
        &self,
        staff: f64,
        capacity: f64,
    ) -> Result<Option<String>, crate::error::ApiError> {
        let ctx = Ctx::new().obj("business", |business| {
            business.num("staff", staff).num("capacity", capacity)
        });
        for hint in self.compiled.hints() {
            let matches = hint.when_expr.eval_bool(&ctx).map_err(fail::internal)?;
            if matches {
                return Ok(Some(hint.key.clone()));
            }
        }
        Ok(None)
    }

    /// First matching `needs.mood_rules` entry.
    pub(crate) fn mood(&self, needs: Needs) -> Result<Mood, crate::error::ApiError> {
        let ctx = Ctx::new().obj("avatar", |avatar| {
            avatar.obj("needs", |need| {
                need.num("food", f64::from(needs.food))
                    .num("rest", f64::from(needs.rest))
                    .num("fun", f64::from(needs.fun))
            })
        });
        for rule in self.compiled.mood_rules() {
            let matches = rule.when_expr.eval_bool(&ctx).map_err(fail::internal)?;
            if matches {
                return Ok(rule.mood);
            }
        }
        Ok(Mood::Content)
    }

    /// Needs formula, then the homeless multiplier when it applies.
    pub(crate) fn productivity(
        &self,
        needs: Needs,
        housing: Housing,
    ) -> Result<f64, crate::error::ApiError> {
        let ctx = Ctx::new().obj("avatar", |avatar| {
            avatar.obj("needs", |need| {
                need.num("food", f64::from(needs.food))
                    .num("rest", f64::from(needs.rest))
                    .num("fun", f64::from(needs.fun))
            })
        });
        let mut value = self
            .compiled
            .productivity()
            .eval_f64(&ctx)
            .map_err(fail::internal)?;
        if housing == Housing::Homeless {
            value *= self.bundle().housing.homeless.productivity_mult;
        }
        Ok(value)
    }

    /// Statutory minimum, in centi-coins, scaled by the city wage index.
    pub(crate) fn min_wage(
        reality: &RealitySnapshot,
        wage_index: f64,
    ) -> Result<i64, crate::error::ApiError> {
        let coins = reality.min_wage_ppp_per_hour * wage_index;
        Ok(Coins::from_coins_f64(coins)
            .map_err(|_| fail::internal("minimum wage is not finite"))?
            .centi())
    }

    /// Hourly wage in centi-coins from the ISCO major-group rate.
    pub(crate) fn hourly_wage(
        &self,
        profession: &Profession,
        seniority: Seniority,
        reality: &RealitySnapshot,
        wage_index: f64,
        productivity: f64,
    ) -> Result<i64, crate::error::ApiError> {
        let base = reality
            .wages_ppp_per_hour
            .get(&profession.major)
            .copied()
            .ok_or_else(|| fail::internal("missing wage for profession major"))?;
        let mult = match seniority {
            Seniority::Junior => self.bundle().professions.seniority.junior.mult,
            Seniority::Regular => self.bundle().professions.seniority.regular.mult,
            Seniority::Senior => self.bundle().professions.seniority.senior.mult,
        };
        let coins = base * mult * wage_index * productivity;
        Ok(Coins::from_coins_f64(coins)
            .map_err(|_| fail::internal("hourly wage is not finite"))?
            .centi())
    }

    /// Profession row, if `id` is in the bundle.
    #[must_use]
    pub(crate) fn profession(&self, id: &str) -> Option<&Profession> {
        self.bundle()
            .professions
            .list
            .iter()
            .find(|item| item.id == id)
    }

    /// School kind for a profession's education tier.
    ///
    /// `none` studies at a school, `vocational` at a college, `degree` at a
    /// university.
    #[must_use]
    pub(crate) fn school_kind(tier: EducationTier) -> CivicKind {
        match tier {
            EducationTier::None => CivicKind::School,
            EducationTier::Vocational => CivicKind::College,
            EducationTier::Degree => CivicKind::University,
        }
    }

    /// Training fee in centi-coins, paid up front.
    pub(crate) fn training_fee(&self, days: u32) -> Result<i64, crate::error::ApiError> {
        let per_day = self
            .bundle()
            .professions
            .training
            .fee_coins()
            .map_err(|_| fail::internal("training fee is not finite"))?;
        let days = i64::from(days);
        per_day
            .centi()
            .checked_mul(days)
            .ok_or_else(|| fail::internal("training fee overflow"))
    }

    /// Familiarity name from the configured visit thresholds.
    #[must_use]
    pub(crate) fn familiarity(&self, visits: i32) -> Familiarity {
        let thresholds = &self.bundle().bond.familiarity_thresholds;
        rules::familiarity_of(
            visits,
            thresholds.known,
            thresholds.regular,
            thresholds.favourite,
        )
    }

    /// Travel quotes. See [`rules::travel_offers`].
    pub(crate) fn travel(
        &self,
        from: (f64, f64),
        to: (f64, f64),
    ) -> Result<Vec<TravelOffer>, crate::error::ApiError> {
        rules::travel_offers(self.bundle(), from, to)
    }

    /// Walk speed from `travel.modes.walk`, used for in-city nudges.
    #[must_use]
    pub(crate) fn walk_kmh(&self) -> f64 {
        self.bundle().travel.modes.walk.kmh
    }

    /// Share the active bundle so callers can format names.
    #[must_use]
    pub(crate) fn compiled(&self) -> &CompiledBundle {
        self.compiled
    }
}
