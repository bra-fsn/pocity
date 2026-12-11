//! Graduation. A finished course starts the new profession at junior.

use serde_json::json;
use terra_core::domain::{PoiId, Seniority, Workplace, parse_workplace};

use crate::ctx::{CityCtx, Place, Stage};
use crate::rules;

/// The `training` stage.
pub struct Training;

/// Static stage value used by the pipeline.
pub static STAGE: Training = Training;

impl Stage for Training {
    fn name(&self) -> &'static str {
        "training"
    }

    fn run<'a>(
        &'a self,
        ctx: &'a mut CityCtx,
    ) -> futures::future::BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let end = ctx
                .hour
                .end()
                .ok_or_else(|| anyhow::anyhow!("game hour has no end"))?;
            let count = ctx.avatars.len();
            for index in 0..count {
                if ctx.avatars[index].skips_life() {
                    continue;
                }
                let Some(training) = ctx.avatars[index].training.clone() else {
                    continue;
                };
                if training.until > end {
                    continue;
                }
                let profession = training.profession.clone();
                let home = ctx.avatars[index].home_plot_id.clone();
                let lon = ctx.avatars[index].lon;
                let lat = ctx.avatars[index].lat;
                let origin = centroid_or_here(ctx, home.as_deref(), lon, lat);
                let workplace = nearest_workplace(&ctx.places, &profession, origin, &ctx.config);
                let account = ctx.avatars[index].account_id;
                {
                    let avatar = &mut ctx.avatars[index];
                    avatar.profession.clone_from(&profession);
                    avatar.seniority = Seniority::Junior;
                    avatar.hours_worked = 0;
                    avatar.training = None;
                    avatar.just_graduated = true;
                    avatar.dirty = true;
                    avatar.workplace_business_id = None;
                    avatar.workplace_poi_id = None;
                    avatar.wage_override = None;
                    if let Some(place) = workplace {
                        assign_workplace(avatar, &place);
                    }
                }
                ctx.push_notify(
                    account,
                    "training_done",
                    json!({ "profession": profession }),
                );
                ctx.push_diary(
                    account,
                    json!({ "k": "training_done", "profession": profession }),
                );
            }
            Ok(())
        })
    }
}

fn centroid_or_here(ctx: &CityCtx, home: Option<&str>, lon: f64, lat: f64) -> (f64, f64) {
    home.and_then(|plot| ctx.home_centroids.get(plot).copied())
        .unwrap_or((lon, lat))
}

fn nearest_workplace(
    places: &[Place],
    profession: &str,
    origin: (f64, f64),
    config: &terra_core::cel::CompiledBundle,
) -> Option<Place> {
    let spec = config
        .bundle()
        .professions
        .list
        .iter()
        .find(|row| row.id == profession)?;
    let mut best: Option<(u64, f64, Place)> = None;
    for place in places {
        if place.frozen || !matches_workplace(place, &spec.workplaces) {
            continue;
        }
        let distance = rules::distance_m(origin.0, origin.1, place.lon, place.lat);
        let seed = place_seed(&place.id);
        let replace = match &best {
            None => true,
            Some((best_seed, best_distance, _)) => {
                distance + 1.0 < *best_distance
                    || ((distance - best_distance).abs() <= 1.0 && seed < *best_seed)
            }
        };
        if replace {
            best = Some((seed, distance, place.clone()));
        }
    }
    best.map(|(_, _, place)| place)
}

fn matches_workplace(place: &Place, workplaces: &[String]) -> bool {
    workplaces.iter().any(|kind| match parse_workplace(kind) {
        Ok(Workplace::Business(category)) => place.category == Some(category),
        Ok(Workplace::Civic(civic)) => place.civic_kind == Some(civic),
        Ok(Workplace::Office) | Err(_) => false,
    })
}

fn assign_workplace(avatar: &mut crate::ctx::AvatarRow, place: &Place) {
    if let Some(business) = place.business_id {
        avatar.workplace_business_id = Some(business);
        avatar.workplace_poi_id = None;
        return;
    }
    if place.id.parse::<PoiId>().is_ok() {
        avatar.workplace_poi_id = Some(place.id.clone());
        avatar.workplace_business_id = None;
    }
}

fn place_seed(id: &str) -> u64 {
    let hash = blake3::hash(format!("plot:{id}").as_bytes());
    u64::from_le_bytes(hash.as_bytes()[0..8].try_into().unwrap_or([0; 8]))
}
